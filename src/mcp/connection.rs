//! One MCP connection contract; transport-specific Send/close behavior stays private.

use super::{
    McpError, McpProbeCleanup,
    config::Target,
    oauth::OAuthAuthContext,
    resource::{ListPage, ReadPage},
    transport::{self, DispatchAdmission, MAX_WIRE_BYTES},
};
use crate::{TurnCancellation, permissions::EffectivePermissions};
use rmcp::model::{
    CallToolRequest, CallToolRequestParams, CallToolResult, ClientCapabilities,
    ClientJsonRpcMessage, ClientNotification, ClientRequest, Implementation, InitializeRequest,
    InitializeRequestParams, InitializeResult, InitializedNotification, ListResourcesRequest,
    ListToolsRequest, ListToolsResult, NumberOrString, PaginatedRequestParams, ProtocolVersion,
    ReadResourceRequest, ReadResourceRequestParams, RequestId,
};
use serde::de::DeserializeOwned;
use serde_json::{Map, Value};
use std::sync::Arc;
#[cfg(any(windows, target_os = "macos"))]
use std::sync::atomic::{AtomicI64, Ordering};
use tokio::runtime::Handle;

#[derive(Clone, Copy)]
pub(super) struct Negotiated {
    pub version: &'static str,
    pub tools: bool,
    pub resources: bool,
    pub bytes: usize,
}

pub(super) enum Connection {
    #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
    GoogleWorkspace(super::google::Connection),
    Http(transport::Connection),
    #[cfg(any(windows, target_os = "macos"))]
    Stdio {
        transport: super::stdio::StdioConnection,
        request_id: AtomicI64,
    },
}

impl Target {
    pub(super) fn requires_https_client(&self) -> bool {
        matches!(
            self,
            Self::OAuthHttp { .. }
                | Self::Http { external: true, .. }
                | Self::Http { catalog: true, .. }
                | Self::BearerHttp { external: true, .. }
                | Self::BearerHttp { catalog: true, .. }
        )
    }
}

impl Connection {
    pub(super) fn stderr_diagnostic(&self) -> Option<String> {
        match self {
            #[cfg(any(windows, target_os = "macos"))]
            Self::Stdio { transport, .. } => transport.stderr_diagnostic(),
            _ => None,
        }
    }

    pub(super) fn open(
        target: &Target,
        permissions: Option<&EffectivePermissions>,
        http: Option<&super::http_route::WireClient>,
        auth: Option<&Arc<dyn OAuthAuthContext>>,
        handle: &Handle,
        cancellation: &TurnCancellation,
        observe_resource_changes: bool,
    ) -> Result<Self, McpError> {
        if cancellation.is_cancelled() {
            return Err(McpError::Cancelled);
        }
        if permissions.is_some_and(EffectivePermissions::is_unrestricted) {
            return Err(McpError::LaunchDenied);
        }
        // HTTP requests are made by Clew for the admitted saved service.
        // The repository sandbox policy below authorizes local process launches,
        // not requests by the host's HTTP transport.
        match target {
            Target::Http {
                url,
                headers,
                external,
                catalog: _,
            } => Ok(Self::Http(
                transport::Connection::new(
                    http.ok_or(McpError::Unavailable)?.clone(),
                    url.clone(),
                    handle.clone(),
                    observe_resource_changes,
                )
                .with_plugin_headers(headers.clone())
                .with_managed(*external),
            )),
            Target::BearerHttp {
                url,
                id,
                reference,
                headers,
                managed,
                external: _,
                catalog: _,
            } => Ok(Self::Http(
                transport::Connection::new_bearer(
                    http.ok_or(McpError::Unavailable)?.clone(),
                    url.clone(),
                    handle.clone(),
                    id.clone(),
                    reference.clone(),
                    auth.ok_or(McpError::AuthRequired)?.clone(),
                    observe_resource_changes,
                )
                .with_plugin_headers(headers.clone())
                .with_managed(*managed),
            )),
            Target::OAuthHttp {
                headers,
                url,
                binding,
                managed,
                ..
            } => {
                let auth = auth.ok_or(McpError::AuthRequired)?;
                Ok(Self::Http(
                    transport::Connection::new_authorized(
                        http.ok_or(McpError::Unavailable)?.clone(),
                        url.clone(),
                        handle.clone(),
                        binding.clone(),
                        auth.clone(),
                        observe_resource_changes,
                    )
                    .with_plugin_headers(headers.clone())
                    .with_managed(*managed),
                ))
            }
            Target::GoogleWorkspace(receipt) => {
                let permissions = permissions.ok_or(McpError::LaunchDenied)?;
                #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
                return Ok(Self::GoogleWorkspace(super::google::Connection::new(
                    auth.ok_or(McpError::AuthRequired)?.clone(),
                    receipt,
                    permissions,
                )?));
                #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
                {
                    let _ = (receipt, permissions);
                    Err(McpError::UnsupportedPlatform)
                }
            }
            Target::Stdio(config) => {
                let permissions = permissions.ok_or(McpError::LaunchDenied)?;
                #[cfg(any(windows, target_os = "macos"))]
                return Ok(Self::Stdio {
                    transport: super::stdio::StdioConnection::start(
                        config,
                        permissions,
                        cancellation,
                        observe_resource_changes,
                    )?,
                    request_id: AtomicI64::new(1),
                });
                #[cfg(not(any(windows, target_os = "macos")))]
                {
                    let _ = (config, permissions);
                    Err(McpError::UnsupportedPlatform)
                }
            }
        }
    }

    pub(super) fn observe_probe_challenge(&mut self) {
        match self {
            Self::Http(http) => http.observe_probe_challenge(),
            #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
            Self::GoogleWorkspace(_) => {}
            #[cfg(any(windows, target_os = "macos"))]
            Self::Stdio { .. } => {}
        }
    }

    pub(super) fn uses_network(&self) -> bool {
        match self {
            Self::Http(_) => true,
            #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
            Self::GoogleWorkspace(_) => true,
            #[cfg(any(windows, target_os = "macos"))]
            Self::Stdio { .. } => false,
        }
    }

    pub(super) fn catalog(&self) -> Option<&transport::CatalogUpdates> {
        match self {
            Self::Http(http) => Some(&http.catalog),
            #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
            Self::Stdio { transport, .. } => Some(&transport.catalog),
            #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
            Self::GoogleWorkspace(_) => None,
        }
    }

    pub(super) fn is_open(&self) -> bool {
        self.connected() && !self.catalog().is_some_and(|c| c.dirty())
    }

    pub(super) fn connected(&self) -> bool {
        match self {
            Self::Http(http) => http.is_open(),
            #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
            Self::GoogleWorkspace(google) => google.is_open(),
            #[cfg(any(windows, target_os = "macos"))]
            Self::Stdio { transport, .. } => transport.is_open(),
        }
    }

    pub(super) async fn auth_current(&self) -> bool {
        match self {
            Self::Http(http) => http.auth_current().await,
            #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
            Self::GoogleWorkspace(conn) => conn.auth_current().await,
            #[cfg(any(windows, target_os = "macos"))]
            Self::Stdio { .. } => true,
        }
    }

    pub(super) fn call_dispatched(&self) -> bool {
        match self {
            Self::Http(http) => http.call_dispatched(),
            #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
            Self::GoogleWorkspace(google) => google.call_dispatched(),
            #[cfg(any(windows, target_os = "macos"))]
            Self::Stdio { transport, .. } => transport.call_dispatched(),
        }
    }

    fn next_id(&self) -> RequestId {
        match self {
            Self::Http(http) => http.call_id(),
            #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
            Self::GoogleWorkspace(google) => google.call_id(),
            #[cfg(any(windows, target_os = "macos"))]
            Self::Stdio { request_id, .. } => {
                NumberOrString::Number(request_id.fetch_add(1, Ordering::Relaxed))
            }
        }
    }

    pub(super) fn call_id(&self) -> RequestId {
        self.next_id()
    }

    pub(super) fn begin_call(&self, id: RequestId) -> bool {
        match self {
            Self::Http(http) => http.begin_call(id),
            #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
            Self::GoogleWorkspace(google) => google.begin_call(),
            #[cfg(any(windows, target_os = "macos"))]
            Self::Stdio { transport, .. } => transport.begin_call(),
        }
    }

    pub(super) fn finish_call(&self) {
        match self {
            Self::Http(http) => http.finish_call(),
            #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
            Self::GoogleWorkspace(_) => {}
            #[cfg(any(windows, target_os = "macos"))]
            Self::Stdio { .. } => {}
        }
    }

    pub(super) async fn initialize(&self) -> Result<Negotiated, McpError> {
        if let Some(catalog) = self.catalog()
            && let Some(negotiated) = *catalog
                .negotiated
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
        {
            return Ok(Negotiated {
                bytes: 0,
                ..negotiated
            });
        }
        let negotiated = match self {
            Self::Http(http) => http.initialize().await,
            #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
            Self::GoogleWorkspace(google) => google.initialize().await,
            #[cfg(any(windows, target_os = "macos"))]
            Self::Stdio { transport, .. } => {
                let id = self.next_id();
                let (init, bytes): (InitializeResult, usize) =
                    stdio_exchange(transport, initialize_request(), id, MAX_WIRE_BYTES, None)
                        .await?;
                let negotiated = initialized(&init, bytes)?;
                transport
                    .request(initialized_notification(), None, MAX_WIRE_BYTES, None)
                    .await?;
                Ok(negotiated)
            }
        }?;
        if let Some(catalog) = self.catalog() {
            *catalog
                .negotiated
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(negotiated);
        }
        Ok(negotiated)
    }

    pub(super) async fn list(
        &self,
        cursor: Option<String>,
        limit: usize,
    ) -> Result<(ListToolsResult, usize), McpError> {
        match self {
            Self::Http(http) => http.list(cursor, limit).await,
            #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
            Self::GoogleWorkspace(google) => google.list(cursor, limit),
            #[cfg(any(windows, target_os = "macos"))]
            Self::Stdio { transport, .. } => {
                stdio_exchange(transport, list_request(cursor), self.next_id(), limit, None).await
            }
        }
    }

    pub(super) async fn list_resources(
        &self,
        id: RequestId,
        cursor: Option<String>,
        limit: usize,
        admission: DispatchAdmission,
    ) -> Result<(ListPage, usize), McpError> {
        match self {
            Self::Http(http) => http.list_resources(id, cursor, limit, admission).await,
            #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
            Self::GoogleWorkspace(_) => Err(McpError::StaleResource),
            #[cfg(any(windows, target_os = "macos"))]
            Self::Stdio { transport, .. } => {
                stdio_exchange(
                    transport,
                    list_resources_request(cursor),
                    id,
                    limit,
                    admission,
                )
                .await
            }
        }
    }

    pub(super) async fn read_resource(
        &self,
        id: RequestId,
        uri: String,
        limit: usize,
        admission: DispatchAdmission,
    ) -> Result<(ReadPage, usize), McpError> {
        match self {
            Self::Http(http) => http.read_resource(id, uri, limit, admission).await,
            #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
            Self::GoogleWorkspace(_) => Err(McpError::StaleResource),
            #[cfg(any(windows, target_os = "macos"))]
            Self::Stdio { transport, .. } => {
                stdio_exchange(transport, read_resource_request(uri), id, limit, admission).await
            }
        }
    }

    pub(super) async fn call(
        &self,
        id: RequestId,
        name: String,
        arguments: Map<String, Value>,
        admission: DispatchAdmission,
    ) -> Result<CallToolResult, McpError> {
        match self {
            Self::Http(http) => http.call(id, name, arguments, admission).await,
            #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
            Self::GoogleWorkspace(google) => google.call(name, arguments, admission).await,
            #[cfg(any(windows, target_os = "macos"))]
            Self::Stdio { transport, .. } => Ok(stdio_exchange(
                transport,
                call_request(name, arguments),
                id,
                MAX_WIRE_BYTES,
                admission,
            )
            .await?
            .0),
        }
    }

    pub(super) fn close(&self, notify_current: bool, allow_network: bool) {
        match self {
            Self::Http(http) => http.close(notify_current, allow_network),
            #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
            Self::GoogleWorkspace(google) => google.close(),
            #[cfg(any(windows, target_os = "macos"))]
            Self::Stdio { transport, .. } => transport.close(),
        }
    }

    pub(super) async fn wait_closed(&self) -> McpProbeCleanup {
        match self {
            Self::Http(http) => {
                http.wait_closed().await;
                // Local HTTP transport stopped. Remote retirement is best effort.
                McpProbeCleanup::TransportClosed
            }
            #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
            Self::GoogleWorkspace(google) => {
                if google.wait_closed().await {
                    McpProbeCleanup::ProcessGroupReclaimed
                } else {
                    McpProbeCleanup::Unconfirmed
                }
            }
            #[cfg(any(windows, target_os = "macos"))]
            Self::Stdio { transport, .. } => {
                if transport.wait_closed().await {
                    McpProbeCleanup::ProcessGroupReclaimed
                } else {
                    McpProbeCleanup::Unconfirmed
                }
            }
        }
    }
}

#[cfg(any(windows, target_os = "macos"))]
async fn stdio_exchange<T: DeserializeOwned>(
    transport: &super::stdio::StdioConnection,
    request: ClientRequest,
    id: RequestId,
    limit: usize,
    admission: DispatchAdmission,
) -> Result<(T, usize), McpError> {
    let (result, bytes) = transport
        .request(
            ClientJsonRpcMessage::request(request, id.clone()),
            Some(id),
            limit,
            admission,
        )
        .await?;
    Ok((
        serde_json::from_value(result).map_err(|_| McpError::Protocol)?,
        bytes,
    ))
}

pub(super) fn initialize_request() -> ClientRequest {
    let params = InitializeRequestParams::new(
        ClientCapabilities::default(),
        Implementation::new("clew", env!("CARGO_PKG_VERSION")),
    )
    .with_protocol_version(ProtocolVersion::LATEST_WITH_INITIALIZE);
    ClientRequest::InitializeRequest(InitializeRequest::new(params))
}

pub(super) fn initialized(init: &InitializeResult, bytes: usize) -> Result<Negotiated, McpError> {
    let version = match init.protocol_version.as_str() {
        "2024-11-05" => "2024-11-05",
        "2025-03-26" => "2025-03-26",
        "2025-06-18" => "2025-06-18",
        "2025-11-25" => "2025-11-25",
        _ => return Err(McpError::Protocol),
    };
    Ok(Negotiated {
        version,
        tools: init.capabilities.tools.is_some(),
        resources: init.capabilities.resources.is_some(),
        bytes,
    })
}

pub(super) fn initialized_notification() -> ClientJsonRpcMessage {
    ClientJsonRpcMessage::notification(ClientNotification::InitializedNotification(
        InitializedNotification::default(),
    ))
}

pub(super) fn list_request(cursor: Option<String>) -> ClientRequest {
    ClientRequest::ListToolsRequest(ListToolsRequest::with_param(
        PaginatedRequestParams::default().with_cursor(cursor),
    ))
}

pub(super) fn call_request(name: String, arguments: Map<String, Value>) -> ClientRequest {
    ClientRequest::CallToolRequest(CallToolRequest::new(
        CallToolRequestParams::new(name).with_arguments(arguments),
    ))
}

pub(super) fn list_resources_request(cursor: Option<String>) -> ClientRequest {
    ClientRequest::ListResourcesRequest(ListResourcesRequest::with_param(
        PaginatedRequestParams::default().with_cursor(cursor),
    ))
}

pub(super) fn read_resource_request(uri: String) -> ClientRequest {
    ClientRequest::ReadResourceRequest(ReadResourceRequest::new(ReadResourceRequestParams::new(
        uri,
    )))
}
