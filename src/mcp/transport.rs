//! rmcp messages on Clew's authenticated, bounded HTTP transport. Reinitialization
//! must never replay a business POST after a lost session or response.

use super::{
    McpError,
    connection::{
        Negotiated, call_request, initialize_request, initialized, initialized_notification,
        list_request, list_resources_request, read_resource_request,
    },
    image::VerifiedMcpImage,
    oauth::{self, OAuthAccess, OAuthAuthContext, OAuthBinding, OAuthError, OAuthRejection},
    resource::{ListPage, ReadPage},
};
use super::{
    config::McpPluginHeaders,
    http_route::{Failure, WireClient},
};
use crate::{ToolResult, TurnCancellation};
use futures::{StreamExt, TryStreamExt};
use reqwest::{
    Response, StatusCode,
    header::{ACCEPT, AUTHORIZATION, CONTENT_TYPE, HeaderValue},
};
use rmcp::model::{
    CallToolResult, CancelledNotification, CancelledNotificationParam, ClientJsonRpcMessage,
    ClientNotification, ClientRequest, ClientResult, ContentBlock, InitializeResult,
    JsonRpcMessage, ListToolsResult, NumberOrString, RequestId, ResourceContents,
};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Map, Value, json};
use std::{
    collections::HashSet,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicI64, Ordering},
    },
    time::Duration,
};
use tokio::{runtime::Handle, sync::watch};
use tracing::instrument::WithSubscriber;
use url::Url;

pub(super) type DispatchAdmission = Option<Arc<dyn Fn() -> Result<(), McpError> + Send + Sync>>;

pub(super) const MAX_WIRE_BYTES: usize = 16 * 1024 * 1024;
pub(super) const MAX_OUTPUT_BYTES: usize = 32 * 1024;
const SESSION: &str = "mcp-session-id";
const PROTOCOL: &str = "mcp-protocol-version";
const MEDIA: &str = "application/json, text/event-stream";
pub(super) const CLOSE_TIMEOUT: Duration = Duration::from_secs(2);

#[derive(Default)]
struct WireState {
    session: Option<HeaderValue>,
    version: Option<HeaderValue>,
    closed: bool,
    current_call: Option<RequestId>,
    call_dispatched: bool,
    access: Option<OAuthAccess>,
}

#[derive(Clone)]
struct AuthTransport {
    binding: OAuthBinding,
    context: Arc<dyn OAuthAuthContext>,
}

#[derive(Clone)]
struct BearerTransport {
    id: String,
    reference: String,
    context: Arc<dyn OAuthAuthContext>,
}

pub(super) struct Connection {
    auth: Option<AuthTransport>,
    bearer: Option<BearerTransport>,
    plugin_headers: Option<McpPluginHeaders>,
    managed: bool,
    observe_probe_challenge: bool,
    pub(super) catalog: CatalogUpdates,
    client: WireClient,
    url: Url,
    handle: Handle,
    wire: Mutex<WireState>,
    request_id: AtomicI64,
    closed: watch::Sender<bool>,
    revoked: TurnCancellation,
}

#[derive(Deserialize)]
struct ServerMethod {
    method: String,
}

type ServerMessage = JsonRpcMessage<ServerMethod, Value, ServerMethod>;

fn quiet() -> tracing::Dispatch {
    // Do not attach library-level spans/events containing URLs or remote data,
    // even when Clew trace logging is in diagnostic mode.
    tracing::Dispatch::new(tracing::subscriber::NoSubscriber::default())
}

pub(super) fn build_client() -> Result<crate::http_client::HttpClient, McpError> {
    crate::http_client_builder()
        .no_redirects()
        .no_retries()
        .connect_timeout(Duration::from_secs(4))
        .build()
        .map_err(|_| McpError::Unavailable)
}

fn wire_failure(error: Failure) -> McpError {
    match error {
        Failure::Proxy => McpError::NetworkProxy,
        Failure::Timeout | Failure::ConnectTimeout => McpError::Timeout,
        Failure::Connect | Failure::Unavailable => McpError::Unavailable,
    }
}

impl Connection {
    pub(super) fn new(
        client: impl Into<WireClient>,
        url: Url,
        handle: Handle,
        observe_resource_changes: bool,
    ) -> Self {
        Self {
            auth: None,
            bearer: None,
            plugin_headers: None,
            managed: false,
            observe_probe_challenge: false,
            catalog: CatalogUpdates::new(observe_resource_changes),
            client: client.into(),
            url,
            handle,
            wire: Mutex::default(),
            request_id: AtomicI64::new(1),
            closed: watch::channel(false).0,
            revoked: TurnCancellation::new(),
        }
    }

    pub(super) fn with_plugin_headers(mut self, headers: Option<McpPluginHeaders>) -> Self {
        self.plugin_headers = headers;
        self
    }

    pub(super) fn with_managed(mut self, enabled: bool) -> Self {
        self.managed = enabled;
        self
    }

    pub(super) fn new_authorized(
        client: impl Into<WireClient>,
        url: Url,
        handle: Handle,
        binding: OAuthBinding,
        context: Arc<dyn OAuthAuthContext>,
        observe_resource_changes: bool,
    ) -> Self {
        let mut transport = Self::new(client, url, handle, observe_resource_changes);
        transport.auth = Some(AuthTransport { binding, context });
        transport
    }

    pub(super) fn new_bearer(
        client: impl Into<WireClient>,
        url: Url,
        handle: Handle,
        id: String,
        reference: String,
        context: Arc<dyn OAuthAuthContext>,
        observe_resource_changes: bool,
    ) -> Self {
        let mut connection = Self::new(client, url, handle, observe_resource_changes);
        connection.bearer = Some(BearerTransport {
            id,
            reference,
            context,
        });
        connection
    }

    pub(super) async fn auth_current(&self) -> bool {
        if let Some(bearer) = &self.bearer {
            return matches!(
                bearer
                    .context
                    .protected_bearer(&bearer.id, &self.url, &bearer.reference)
                    .await,
                Ok(Some(_))
            );
        }
        let Some(auth) = &self.auth else { return true };
        let epoch = self
            .wire
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .access
            .as_ref()
            .map(OAuthAccess::grant_epoch);
        match epoch {
            Some(epoch) => auth
                .context
                .current(&auth.binding, epoch)
                .await
                .unwrap_or(false),
            None => false,
        }
    }

    pub(super) fn call_dispatched(&self) -> bool {
        self.wire
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .call_dispatched
    }

    async fn authorized_access(&self) -> Result<Option<OAuthAccess>, McpError> {
        if let Some(bearer) = &self.bearer {
            return bearer
                .context
                .request_bearer(&bearer.id, &self.url, &bearer.reference)
                .await
                .map_err(auth_error)?
                .map(Some)
                .ok_or(McpError::AuthRequired);
        }
        let Some(auth) = &self.auth else {
            return Ok(None);
        };
        let epoch = self
            .wire
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .access
            .as_ref()
            .map(OAuthAccess::grant_epoch);
        if let Some(epoch) = epoch
            && !auth
                .context
                .current(&auth.binding, epoch)
                .await
                .map_err(auth_error)?
        {
            return Err(McpError::AuthRequired);
        }
        let access = auth
            .context
            .access(&auth.binding, &self.revoked)
            .await
            .map_err(auth_error)?
            .ok_or(McpError::AuthRequired)?;
        if epoch.is_some_and(|old| old != access.grant_epoch())
            || !auth
                .context
                .current(&auth.binding, access.grant_epoch())
                .await
                .map_err(auth_error)?
        {
            return Err(McpError::AuthRequired);
        }
        Ok(Some(access))
    }

    pub(super) fn observe_probe_challenge(&mut self) {
        self.observe_probe_challenge = true;
    }

    fn response_error(&self, response: &Response) -> McpError {
        if response.status() == StatusCode::UNAUTHORIZED
            && (self.auth.is_some()
                || self.bearer.is_some()
                || (self.observe_probe_challenge
                    && (self.managed || oauth::has_bearer_challenge(response.headers()))))
        {
            return McpError::AuthRequired;
        }
        if self.auth.is_some() {
            if response.status() == StatusCode::FORBIDDEN
                && oauth::insufficient_scope(response.headers())
            {
                return McpError::InsufficientScope;
            }
        }
        response_error(response.status())
    }

    fn next_id(&self) -> RequestId {
        NumberOrString::Number(self.request_id.fetch_add(1, Ordering::Relaxed))
    }

    pub(super) fn call_id(&self) -> RequestId {
        self.next_id()
    }

    pub(super) fn is_open(&self) -> bool {
        !self
            .wire
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .closed
    }

    pub(super) fn begin_call(&self, id: RequestId) -> bool {
        let mut state = self
            .wire
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if state.closed || state.current_call.is_some() {
            return false;
        }
        state.current_call = Some(id);
        state.call_dispatched = false;
        true
    }

    pub(super) fn finish_call(&self) {
        self.wire
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .current_call = None;
    }

    pub(super) async fn wait_closed(&self) {
        let mut closed = self.closed.subscribe();
        let _ = closed.wait_for(|closed| *closed).await;
    }

    pub(super) async fn initialize(&self) -> Result<Negotiated, McpError> {
        self.initialize_with_admission(None).await
    }

    async fn initialize_with_admission(
        &self,
        admission: DispatchAdmission,
    ) -> Result<Negotiated, McpError> {
        let id = self.next_id();
        let (response, bytes) = self
            .exchange::<InitializeResult>(
                initialize_request(),
                id,
                true,
                MAX_WIRE_BYTES,
                admission.clone(),
            )
            .await?;
        let negotiated = initialized(&response, bytes)?;
        {
            let mut state = self
                .wire
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if state.closed {
                return Err(McpError::Stopped);
            }
            state.version = Some(HeaderValue::from_static(negotiated.version));
        }
        let initialized = initialized_notification();
        let response = self.post(&initialized, admission).await?;
        if !matches!(
            response.status(),
            StatusCode::OK | StatusCode::ACCEPTED | StatusCode::NO_CONTENT
        ) {
            return Err(self.response_error(&response));
        }
        *self
            .catalog
            .negotiated
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(negotiated);
        Ok(negotiated)
    }

    pub(super) async fn list(
        &self,
        cursor: Option<String>,
        limit: usize,
    ) -> Result<(ListToolsResult, usize), McpError> {
        self.exchange(list_request(cursor), self.next_id(), false, limit, None)
            .await
    }

    pub(super) async fn list_resources(
        &self,
        id: RequestId,
        cursor: Option<String>,
        limit: usize,
        admission: DispatchAdmission,
    ) -> Result<(ListPage, usize), McpError> {
        self.exchange(list_resources_request(cursor), id, false, limit, admission)
            .await
    }

    pub(super) async fn read_resource(
        &self,
        id: RequestId,
        uri: String,
        limit: usize,
        admission: DispatchAdmission,
    ) -> Result<(ReadPage, usize), McpError> {
        self.exchange(read_resource_request(uri), id, false, limit, admission)
            .await
    }

    pub(super) async fn call(
        &self,
        id: RequestId,
        name: String,
        arguments: Map<String, Value>,
        admission: DispatchAdmission,
    ) -> Result<CallToolResult, McpError> {
        let (result, _) = self
            .exchange(
                call_request(name, arguments),
                id,
                false,
                MAX_WIRE_BYTES,
                admission,
            )
            .await?;
        Ok(result)
    }

    async fn post(
        &self,
        message: &ClientJsonRpcMessage,
        admission: DispatchAdmission,
    ) -> Result<Response, McpError> {
        let access = self.authorized_access().await?;
        // Credential reads/refresh can pause after the owner admitted the tool.
        // Check the same saved identity/allowlist again before marking any send.
        if let Some(admit) = admission {
            admit()?;
        }
        let request = {
            let mut state = self
                .wire
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if state.closed {
                return Err(McpError::Stopped);
            }
            if let Some(access) = &access {
                if state
                    .access
                    .as_ref()
                    .is_some_and(|prior| prior.grant_epoch() != access.grant_epoch())
                {
                    return Err(McpError::AuthRequired);
                }
                state.access = Some(access.clone());
            }
            if let ClientJsonRpcMessage::Request(request) = message
                && state.current_call.as_ref() == Some(&request.id)
            {
                state.call_dispatched = true;
            }
            request_with_session(
                self.client.request(reqwest::Method::POST, self.url.clone()),
                &state,
                self.plugin_headers.as_ref(),
            )
        };
        let response = self
            .client
            .send(request.header(ACCEPT, MEDIA).json(message))
            .with_subscriber(quiet())
            .await
            .map_err(wire_failure)?;
        if response.status() == StatusCode::UNAUTHORIZED
            && (self.managed || self.auth.is_some())
            && let Some(access) = &access
        {
            // A credential was actually attached to this request. Report its
            // sent identity, never whatever credential is current on response.
            if let Some(auth) = &self.auth {
                auth.context
                    .mark_rejected(OAuthRejection::Grant {
                        binding: &auth.binding,
                        access,
                    })
                    .await;
            } else if let Some(bearer) = &self.bearer {
                bearer
                    .context
                    .mark_rejected(OAuthRejection::Bearer {
                        id: &bearer.id,
                        url: &self.url,
                        reference: &bearer.reference,
                        access,
                    })
                    .await;
            }
        }
        Ok(response)
    }

    async fn exchange<T: DeserializeOwned>(
        &self,
        request: ClientRequest,
        id: RequestId,
        initial: bool,
        limit: usize,
        admission: DispatchAdmission,
    ) -> Result<(T, usize), McpError> {
        let mut response = self
            .post(
                &ClientJsonRpcMessage::request(request.clone(), id.clone()),
                admission.clone(),
            )
            .await?;
        if !initial && response.status() == StatusCode::NOT_FOUND {
            // The spec requires a fresh initialize after session expiry. Never replay
            // a possibly side-effecting tool call; only discovery can be repeated.
            let had_session = {
                let mut state = self
                    .wire
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                let had_session = state.session.take().is_some();
                state.version = None;
                had_session
            };
            if had_session {
                if let Some(admit) = &admission {
                    admit()?;
                }
                Box::pin(self.initialize_with_admission(admission.clone())).await?;
                self.catalog.invalidate();
                if matches!(request, ClientRequest::ListToolsRequest(_)) {
                    response = self
                        .post(
                            &ClientJsonRpcMessage::request(request, id.clone()),
                            admission.clone(),
                        )
                        .await?;
                } else {
                    return Err(McpError::CatalogChanged);
                }
            }
        }
        if response.status() != StatusCode::OK {
            return Err(self.response_error(&response));
        }
        {
            let mut state = self
                .wire
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if state.closed {
                return Err(McpError::Stopped);
            }
            let mut headers = response.headers().get_all(SESSION).iter();
            if let Some(session) = headers.next() {
                if headers.next().is_some()
                    || session.as_bytes().is_empty()
                    || session.len() > 256
                    || !session.as_bytes().iter().all(|b| (0x21..=0x7E).contains(b))
                {
                    return Err(McpError::Protocol);
                }
                let mut session = session.clone();
                session.set_sensitive(true);
                state.session = Some(session);
            }
        }
        read_response(response, id, limit, self, admission)
            .with_subscriber(quiet())
            .await
    }

    /// Synchronously retire admission, then post bounded best-effort cleanup from
    /// the already-owned runtime. No remote result or error enters host logs.
    pub(super) fn close(&self, notify_current: bool, allow_network: bool) {
        if !allow_network {
            self.revoked.cancel();
        }
        let state = {
            let mut state = self
                .wire
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if state.closed {
                return;
            }
            let old = std::mem::take(&mut *state);
            state.closed = true;
            old
        };
        let cancel = (notify_current && state.call_dispatched)
            .then(|| state.current_call.clone())
            .flatten();
        if !allow_network || (state.session.is_none() && cancel.is_none()) {
            self.closed.send_replace(true);
            return;
        }
        let client = self.client.clone();
        let url = self.url.clone();
        let revoked = self.revoked.clone();
        let auth = self.auth.clone();
        let bearer = self.bearer.clone();
        let plugin_headers = self.plugin_headers.clone();
        let completed = Closed(self.closed.clone());
        self.handle.spawn(
            async move {
                let _completed = completed;
                let cleanup = async {
                    if let Some(auth) = &auth
                        && !cleanup_current(auth, state.access.as_ref()).await
                    {
                        return;
                    }
                    if let Some(bearer) = &bearer
                        && !matches!(
                            bearer
                                .context
                                .protected_bearer(&bearer.id, &url, &bearer.reference)
                                .await,
                            Ok(Some(_))
                        )
                    {
                        return;
                    }
                    if let Some(id) = cancel {
                        let message = ClientJsonRpcMessage::notification(
                            ClientNotification::CancelledNotification(CancelledNotification::new(
                                CancelledNotificationParam::new(Some(id), None),
                            )),
                        );
                        // Give the cancellation notice a small part of the common close budget,
                        // leaving a chance to end the session when the peer ignores that notice.
                        let _ = tokio::time::timeout(
                            CLOSE_TIMEOUT / 2,
                            client.send(
                                request_with_session(
                                    client.request(reqwest::Method::POST, url.clone()),
                                    &state,
                                    plugin_headers.as_ref(),
                                )
                                .header(ACCEPT, MEDIA)
                                .json(&message),
                            ),
                        )
                        .await;
                    }
                    if state.session.is_some() {
                        if let Some(auth) = &auth
                            && !cleanup_current(auth, state.access.as_ref()).await
                        {
                            return;
                        }
                        if let Some(bearer) = &bearer
                            && !matches!(
                                bearer
                                    .context
                                    .protected_bearer(&bearer.id, &url, &bearer.reference)
                                    .await,
                                Ok(Some(_))
                            )
                        {
                            return;
                        }
                        let _ = client
                            .send(request_with_session(
                                client.request(reqwest::Method::DELETE, url),
                                &state,
                                plugin_headers.as_ref(),
                            ))
                            .await;
                    }
                };
                tokio::select! {
                    biased;
                    _ = revoked.cancelled() => {},
                    _ = tokio::time::timeout(CLOSE_TIMEOUT, cleanup) => {},
                }
            }
            .with_subscriber(quiet()),
        );
    }
}

impl Drop for Connection {
    fn drop(&mut self) {
        self.close(true, true);
    }
}

struct Closed(watch::Sender<bool>);

impl Drop for Closed {
    fn drop(&mut self) {
        self.0.send_replace(true);
    }
}

async fn cleanup_current(auth: &AuthTransport, access: Option<&OAuthAccess>) -> bool {
    match access {
        Some(access) => auth
            .context
            .current(&auth.binding, access.grant_epoch())
            .await
            .unwrap_or(false),
        None => false,
    }
}

pub(super) fn auth_error(error: OAuthError) -> McpError {
    match error {
        OAuthError::Cancelled => McpError::Cancelled,
        OAuthError::Required | OAuthError::BindingChanged | OAuthError::RefreshRejected => {
            McpError::AuthRequired
        }
        OAuthError::RefreshUnconfirmed => McpError::Unavailable,
        OAuthError::InsufficientScope => McpError::InsufficientScope,
        OAuthError::NetworkProxy => McpError::NetworkProxy,
        OAuthError::Timeout => McpError::Timeout,
        _ => McpError::AuthUnavailable,
    }
}

fn request_with_session(
    mut request: reqwest::RequestBuilder,
    state: &WireState,
    plugin_headers: Option<&McpPluginHeaders>,
) -> reqwest::RequestBuilder {
    if let Some(access) = &state.access {
        request = request.header(AUTHORIZATION, access.header.clone());
    }
    if let Some(id) = &state.session {
        request = request.header(SESSION, id.clone());
    }
    if let Some(version) = &state.version {
        request = request.header(PROTOCOL, version.clone());
    }
    if let Some(headers) = plugin_headers {
        if headers.readonly {
            request = request.header("x-mcp-readonly", "true");
        }
        if !headers.toolsets.is_empty() {
            request = request.header(
                "x-mcp-toolsets",
                headers
                    .toolsets
                    .iter()
                    .map(|toolset| toolset.name())
                    // GitHub serves get_me separately from all three selectable categories.
                    .chain(["context"])
                    .collect::<Vec<_>>()
                    .join(","),
            );
        }
        for (name, value) in &headers.custom {
            request = request.header(name, value);
        }
    }
    request
}

fn response_error(status: StatusCode) -> McpError {
    match status {
        StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => McpError::AccessDenied,
        StatusCode::GONE | StatusCode::NOT_FOUND => McpError::Unavailable,
        _ if status.is_redirection() => McpError::Protocol,
        _ => McpError::Unavailable,
    }
}

// A notification invalidates future admissions, not the response already in flight.
pub(super) struct CatalogUpdates {
    dirty: AtomicBool,
    resources: bool,
    pub(super) negotiated: Mutex<Option<Negotiated>>,
}

#[derive(Debug)]
pub(super) enum Incoming<T> {
    Result(T),
    Pong(ClientJsonRpcMessage),
    Notification,
}

impl CatalogUpdates {
    pub(super) fn new(resources: bool) -> Self {
        Self {
            dirty: AtomicBool::new(false),
            resources,
            negotiated: Default::default(),
        }
    }

    pub(super) fn dirty(&self) -> bool {
        self.dirty.load(Ordering::Acquire)
    }

    pub(super) fn begin_listing(&self) {
        self.dirty.store(false, Ordering::Release);
    }

    pub(super) fn invalidate(&self) {
        self.dirty.store(true, Ordering::Release);
    }

    pub(super) fn decode<T: DeserializeOwned>(
        &self,
        bytes: &[u8],
        expected: Option<&RequestId>,
    ) -> Result<Incoming<T>, McpError> {
        let message: ServerMessage =
            serde_json::from_slice(bytes).map_err(|_| McpError::Protocol)?;
        match message {
            JsonRpcMessage::Response(response) if Some(&response.id) == expected => {
                serde_json::from_value(response.result)
                    .map(Incoming::Result)
                    .map_err(|_| McpError::Protocol)
            }
            JsonRpcMessage::Error(error) if expected.is_some() && error.id.as_ref() == expected => {
                Err(McpError::RemoteError)
            }
            JsonRpcMessage::Notification(notification) => {
                let method = notification.notification.method;
                if method == "notifications/tools/list_changed"
                    || (self.resources && method == "notifications/resources/list_changed")
                {
                    self.invalidate();
                }
                Ok(Incoming::Notification)
            }
            JsonRpcMessage::Request(request) => {
                Ok(Incoming::Pong(if request.request.method == "ping" {
                    ClientJsonRpcMessage::response(ClientResult::empty(()), request.id)
                } else {
                    // Unsupported requests receive an error, never execute or kill the peer.
                    ClientJsonRpcMessage::error(
                        rmcp::model::ErrorData::new(
                            rmcp::model::ErrorCode::METHOD_NOT_FOUND,
                            "Method not found",
                            None,
                        ),
                        Some(request.id),
                    )
                }))
            }
            _ => Err(McpError::Protocol),
        }
    }
}

async fn read_response<T: DeserializeOwned>(
    response: Response,
    id: RequestId,
    limit: usize,
    connection: &Connection,
    admission: DispatchAdmission,
) -> Result<(T, usize), McpError> {
    let limit = limit.min(MAX_WIRE_BYTES);
    if response
        .content_length()
        .is_some_and(|len| len > limit as u64)
    {
        return Err(McpError::ResponseTooLarge);
    }
    let media = response
        .headers()
        .get(CONTENT_TYPE)
        .and_then(|header| header.to_str().ok())
        .unwrap_or("")
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    let mut seen = 0usize;
    let oversized = AtomicBool::new(false);
    let stream = response.bytes_stream().map(|chunk| {
        let chunk = chunk.map_err(|_| McpError::Unavailable)?;
        if chunk.len() > limit.saturating_sub(seen) {
            oversized.store(true, Ordering::Relaxed);
            return Err(McpError::ResponseTooLarge);
        }
        seen += chunk.len();
        Ok(chunk)
    });
    let result = match media.as_str() {
        "application/json" => {
            let mut stream = Box::pin(stream);
            let mut bytes = Vec::new();
            while let Some(chunk) = stream.try_next().await? {
                bytes.extend_from_slice(&chunk);
            }
            match connection.catalog.decode(&bytes, Some(&id))? {
                Incoming::Result(value) => Ok(value),
                _ => Err(McpError::Protocol),
            }
        }
        "text/event-stream" => {
            let mut sse = Box::pin(sse_stream::SseStream::from_bytes_stream(stream));
            loop {
                match sse.next().await {
                    Some(Ok(event)) => {
                        // rmcp skips SSE priming frames. The raw bytes still count against the limit.
                        let Some(data) = event.data.filter(|d| !d.is_empty()) else {
                            continue;
                        };
                        // Some compatible servers emit plain-text heartbeat data. They
                        // still consume the shared wire budget, but are not RPC frames.
                        if serde_json::from_str::<Value>(&data).is_err() {
                            continue;
                        }
                        match connection.catalog.decode(data.as_bytes(), Some(&id))? {
                            Incoming::Result(value) => break Ok(value),
                            Incoming::Notification => continue,
                            Incoming::Pong(pong) => {
                                let ack = connection.post(&pong, admission.clone()).await?;
                                if !matches!(
                                    ack.status(),
                                    StatusCode::OK | StatusCode::ACCEPTED | StatusCode::NO_CONTENT
                                ) {
                                    return Err(connection.response_error(&ack));
                                }
                            }
                        }
                    }
                    Some(Err(_)) if oversized.load(Ordering::Relaxed) => {
                        break Err(McpError::ResponseTooLarge);
                    }
                    Some(Err(_)) | None => break Err(McpError::Protocol),
                }
            }
        }
        _ => Err(McpError::Protocol),
    }?;
    Ok((result, seen))
}

const MAX_IMAGE_ATTEMPTS: usize = 2;
const PORTABLE_IMAGE_DATA_OMITTED: &str = "MCP image data omitted from portable output.";

#[cfg(test)]
pub(super) fn project(result: CallToolResult) -> Result<ToolResult, McpError> {
    project_output(result).map(|projected| projected.finish(None))
}

pub(super) struct ProjectedOutput {
    is_error: bool,
    output: String,
    image_summary: Option<Value>,
    images: Vec<VerifiedMcpImage>,
}

impl ProjectedOutput {
    pub(super) fn spill_content(&self) -> Option<&str> {
        (self.output.len() > MAX_OUTPUT_BYTES).then_some(self.output.as_str())
    }

    pub(super) fn finish(self, spilled_path: Option<String>) -> ToolResult {
        let text = bounded_output(self.output, self.image_summary, spilled_path);
        let result = if self.is_error {
            ToolResult::failure(text)
        } else {
            ToolResult::success(text)
        };
        result.with_mcp_images(self.images)
    }
}

pub(super) fn project_output(result: CallToolResult) -> Result<ProjectedOutput, McpError> {
    let is_error = result.is_error == Some(true);
    let raw: HashSet<&str> = result
        .content
        .iter()
        .filter_map(|part| match part {
            ContentBlock::Image(image) if !image.data.is_empty() => Some(image.data.as_str()),
            _ => None,
        })
        .collect();
    let mut projection = Map::new();
    if let Some(mut structured) = result.structured_content {
        if !raw.is_empty() {
            redact_image_duplicates(&mut structured, &raw);
        }
        projection.insert("structuredContent".into(), structured);
    }
    let mut text = Vec::new();
    let mut images = Vec::new();
    let mut attempted = 0;
    let mut omitted = 0;
    for block in &result.content {
        match block {
            ContentBlock::Text(part) => {
                push_text(&mut text, &part.text, &raw);
            }
            ContentBlock::Resource(part) => match &part.resource {
                ResourceContents::TextResourceContents { text: body, .. } => {
                    push_text(&mut text, body, &raw)
                }
                ResourceContents::BlobResourceContents {
                    blob, mime_type, ..
                } => {
                    text.push(json!({"type":"resource", "mimeType":mime_type,
                            "binaryBytes": decoded_binary_len(blob), "dataOmitted": true}));
                }
                _ => {}
            },
            ContentBlock::Image(part) => {
                if matches!(
                    part.mime_type.as_str(),
                    "image/png" | "image/jpeg" | "image/webp" | "image/gif"
                ) && attempted < MAX_IMAGE_ATTEMPTS
                {
                    // Count rejected files too: wire byte limits do not bound decode work alone.
                    attempted += 1;
                    if let Ok(image) = VerifiedMcpImage::from_mcp(&part.mime_type, &part.data) {
                        images.push(image);
                        continue;
                    }
                }
                omitted += 1;
            }
            ContentBlock::ResourceLink(link) => {
                // Metadata only. A link never grants a host/network read.
                text.push(json!({"type":"resource_link", "name":link.name,
                    "description":link.description, "mimeType":link.mime_type, "size":link.size}));
            }
            ContentBlock::Audio(audio) => {
                text.push(json!({"type":"audio", "mimeType":audio.mime_type,
                    "binaryBytes":decoded_binary_len(&audio.data), "dataOmitted":true}));
            }
            _ => {}
        }
    }
    if !text.is_empty() {
        projection.insert("content".into(), Value::Array(text));
    }
    if !images.is_empty() || omitted > 0 {
        projection.insert("image_summary".into(), image_summary(images.len(), omitted));
    }
    if is_error {
        projection.insert("isError".into(), Value::Bool(true));
    }
    if projection.is_empty() {
        return Err(McpError::UnsupportedOutput);
    }
    let image_summary = projection.get("image_summary").cloned();
    Ok(ProjectedOutput {
        is_error,
        output: Value::Object(projection).to_string(),
        image_summary,
        images,
    })
}

fn push_text(parts: &mut Vec<Value>, body: &str, raw: &HashSet<&str>) {
    let text = if exact_image_data(body, raw) {
        PORTABLE_IMAGE_DATA_OMITTED
    } else {
        body
    };
    parts.push(json!({"type":"text", "text":text}));
}

fn bounded_output(
    output: String,
    image_summary: Option<Value>,
    spilled_path: Option<String>,
) -> String {
    if output.len() <= MAX_OUTPUT_BYTES {
        return output;
    }
    // Preserve both ends (including common pagination markers); JSON escaping
    // counts against the explicit byte budget. Never expose actual disk paths.
    const PREVIEW_BUDGET: usize = 2048;
    let mut size = PREVIEW_BUDGET / 2;
    loop {
        let end = output.floor_char_boundary(size);
        let start = output.ceil_char_boundary(output.len() - size);
        let hint = if spilled_path.is_some() {
            "Complete projected output retained temporarily. Use read_mcp_output with path and offset_bytes; follow nextOffsetBytes until null."
        } else {
            "Complete projected output could not be retained. For a read-only query, request a smaller page or narrower range. Do not repeat side effects to recover a result."
        };
        let mut preview = json!({
            "truncated":true, "originalBytes":output.len(),
            "preview":format!("{}\n… {} bytes omitted …\n{}", &output[..end], start-end, &output[start..]),
            "hint":hint
        });
        if let Some(summary) = &image_summary {
            preview["image_summary"] = summary.clone();
        }
        if let Some(path) = &spilled_path {
            preview["path"] = json!(path);
        }
        let encoded = preview.to_string();
        if encoded.len() <= PREVIEW_BUDGET {
            return encoded;
        }
        size = size * PREVIEW_BUDGET / encoded.len();
    }
}

pub(super) fn image_summary(verified: usize, omitted: usize) -> Value {
    let note = match (verified > 0, omitted > 0) {
        (true, true) => {
            "Verified MCP PNG data is omitted from this text record; compatible live requests may carry it separately. Additional invalid, unsupported, or excess images were omitted."
        }
        (true, false) => {
            "Verified MCP PNG data is omitted from this text record; compatible live requests may carry it separately."
        }
        _ => "Unsupported, invalid, or excess MCP image data was omitted.",
    };
    json!({"verified_pngs": verified, "omitted_images": omitted, "note": note})
}

fn exact_image_data(text: &str, raw: &HashSet<&str>) -> bool {
    if raw.is_empty() {
        return false;
    }
    let text = text.trim();
    raw.contains(text)
        || text
            .strip_prefix("data:")
            .and_then(|url| url.split_once(";base64,"))
            .is_some_and(|(_, data)| raw.contains(data))
}

fn redact_image_duplicates(value: &mut Value, raw: &HashSet<&str>) {
    match value {
        Value::String(text) if exact_image_data(text, raw) => {
            *text = PORTABLE_IMAGE_DATA_OMITTED.into();
        }
        Value::Array(items) => {
            for item in items {
                redact_image_duplicates(item, raw);
            }
        }
        Value::Object(fields) => {
            fields.retain(|key, item| {
                if exact_image_data(key, raw) {
                    return false;
                }
                redact_image_duplicates(item, raw);
                true
            });
        }
        _ => {}
    }
}

#[cfg(test)]
pub(super) fn test_response_error(json: &str, id: &RequestId) -> McpError {
    CatalogUpdates::new(false)
        .decode::<Value>(json.as_bytes(), Some(id))
        .unwrap_err()
}

#[cfg(test)]
#[tokio::test]
async fn explicit_external_probe_distinguishes_bare_401_from_forbidden() {
    let new_connection = || {
        Connection::new(
            build_client().unwrap(),
            Url::parse("https://reader.example.test/mcp").unwrap(),
            Handle::current(),
            false,
        )
    };
    let response = |status| {
        Response::from(
            http::Response::builder()
                .status(status)
                .body(reqwest::Body::from(""))
                .unwrap(),
        )
    };

    let mut external = new_connection().with_managed(true);
    external.observe_probe_challenge();
    assert_eq!(
        external.response_error(&response(StatusCode::UNAUTHORIZED)),
        McpError::AuthRequired
    );
    assert_eq!(
        external.response_error(&response(StatusCode::FORBIDDEN)),
        McpError::AccessDenied
    );
    let mut manual = new_connection();
    manual.observe_probe_challenge();
    assert_eq!(
        manual.response_error(&response(StatusCode::UNAUTHORIZED)),
        McpError::AccessDenied
    );
}

#[cfg(test)]
mod proxy_tests {
    use super::*;

    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::TcpListener,
    };

    async fn header(listener: TcpListener) -> String {
        let (mut stream, _) = listener.accept().await.unwrap();
        let mut bytes = Vec::new();
        while !bytes.ends_with(b"\r\n\r\n") {
            bytes.push(stream.read_u8().await.unwrap());
            assert!(bytes.len() < 8192);
        }
        stream
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}")
            .await
            .unwrap();
        String::from_utf8(bytes).unwrap()
    }

    #[tokio::test]
    async fn manual_mcp_socks5_and_socks5h_delegate_dns_and_complete_http() {
        for scheme in ["socks5", "socks5h"] {
            let proxy = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let client = crate::http_client_builder()
                .proxy_for_tests(
                    format!("{scheme}://{}", proxy.local_addr().unwrap())
                        .parse()
                        .unwrap(),
                )
                .no_redirects()
                .no_retries()
                .build()
                .unwrap();
            let fixture = async {
                let (mut stream, _) = proxy.accept().await.unwrap();
                let mut greeting = [0; 3];
                stream.read_exact(&mut greeting).await.unwrap();
                assert_eq!(greeting, [5, 1, 0]);
                stream.write_all(&[5, 0]).await.unwrap();
                let mut request = [0; 5];
                stream.read_exact(&mut request).await.unwrap();
                assert_eq!(&request[..4], &[5, 1, 0, 3]);
                let mut name = vec![0; request[4] as usize];
                stream.read_exact(&mut name).await.unwrap();
                assert_eq!(name, b"manual.fixture.invalid");
                assert_eq!(stream.read_u16().await.unwrap(), 80);
                stream
                    .write_all(&[5, 0, 0, 1, 127, 0, 0, 1, 0, 0])
                    .await
                    .unwrap();
                let mut header = Vec::new();
                while !header.ends_with(b"\r\n\r\n") {
                    assert!(header.len() < 8192);
                    header.push(stream.read_u8().await.unwrap());
                }
                let header = String::from_utf8(header).unwrap().to_ascii_lowercase();
                assert!(header.contains("authorization: bearer fixture-token"));
                stream
                    .write_all(
                        b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}",
                    )
                    .await
                    .unwrap();
            };
            let (response, ()) = tokio::time::timeout(Duration::from_secs(4), async {
                tokio::join!(
                    client.send(
                        client
                            .post("http://manual.fixture.invalid/mcp")
                            .bearer_auth("fixture-token")
                    ),
                    fixture
                )
            })
            .await
            .unwrap();
            assert_eq!(response.unwrap().status(), StatusCode::OK);
        }
    }

    #[tokio::test]
    async fn manual_http_bearer_uses_shared_proxy_but_loopback_is_direct() {
        let proxy = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let proxy_address = proxy.local_addr().unwrap();
        let client = crate::http_client_builder()
            .proxy_for_tests(format!("http://{proxy_address}").parse().unwrap())
            .no_redirects()
            .no_retries()
            .build()
            .unwrap();
        let request = client.send(
            client
                .post("http://remote-mcp.invalid/mcp")
                .bearer_auth("fixture-token"),
        );
        let (response, received) = tokio::time::timeout(Duration::from_secs(3), async {
            tokio::join!(request, header(proxy))
        })
        .await
        .unwrap();
        assert_eq!(response.unwrap().status(), StatusCode::OK);
        assert!(received.starts_with("POST http://remote-mcp.invalid/mcp HTTP/1.1"));
        assert!(
            received
                .to_ascii_lowercase()
                .contains("authorization: bearer fixture-token")
        );

        // Same frozen client, but localhost must not be sent to the now-closed proxy.
        let local = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let request =
            client.send(client.post(format!("http://{}/mcp", local.local_addr().unwrap())));
        let (response, received) = tokio::time::timeout(Duration::from_secs(3), async {
            tokio::join!(request, header(local))
        })
        .await
        .unwrap();
        assert_eq!(response.unwrap().status(), StatusCode::OK);
        assert!(received.starts_with("POST /mcp HTTP/1.1"));
        assert!(
            !received
                .to_ascii_lowercase()
                .contains("proxy-authorization")
        );
    }
}

fn decoded_binary_len(data: &str) -> Option<usize> {
    use base64::Engine;
    // Binary media remains a visible, typed result without feeding base64 to a
    // text-only model or persisting remote executable/binary content.
    base64::engine::general_purpose::STANDARD
        .decode(data)
        .ok()
        .map(|bytes| bytes.len())
}

#[cfg(test)]
mod block4_tests {
    use super::*;

    #[test]
    fn unsupported_server_requests_receive_method_not_found_without_disconnect() {
        let catalog = CatalogUpdates::new(false);
        for method in [
            "roots/list",
            "sampling/createMessage",
            "elicitation/create",
            "future/method",
        ] {
            let frame = json!({"jsonrpc":"2.0","id":"server-request","method":method,"params":{}});
            let incoming = catalog
                .decode::<Value>(&serde_json::to_vec(&frame).unwrap(), None)
                .unwrap();
            let Incoming::Pong(reply) = incoming else {
                panic!("expected protocol reply")
            };
            let reply = serde_json::to_value(reply).unwrap();
            assert_eq!(reply["error"]["code"], -32601);
            assert_eq!(reply["id"], "server-request");
        }
        let Incoming::Pong(reply) = catalog
            .decode::<Value>(br#"{"jsonrpc":"2.0","id":0,"method":"ping"}"#, None)
            .unwrap()
        else {
            panic!("pong")
        };
        assert_eq!(serde_json::to_value(reply).unwrap()["result"], json!({}));
    }

    #[test]
    fn standard_binary_and_link_blocks_are_visible_without_fetch_or_base64_history() {
        let wire = serde_json::from_value(json!({"content":[
            {"type":"resource_link","uri":"https://example.org/private","name":"Reference","mimeType":"text/plain"},
            {"type":"audio","data":"YWJj","mimeType":"audio/wav"},
            {"type":"resource","resource":{"uri":"file:///private","blob":"YWJj","mimeType":"application/octet-stream"}}
        ]})).unwrap();
        let output = project(wire).unwrap();
        let value: Value = serde_json::from_str(output.content()).unwrap();
        assert_eq!(value["content"][0]["type"], "resource_link");
        assert_eq!(value["content"][1]["binaryBytes"], 3);
        assert_eq!(value["content"][2]["binaryBytes"], 3);
        assert!(!output.content().contains("YWJj"));
        assert!(!output.content().contains("private"));
    }
}
