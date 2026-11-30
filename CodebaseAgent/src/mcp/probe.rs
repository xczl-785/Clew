//! A one-owner, explicit probe of the exact saved entry. It does not publish a
//! ToolSpec, grant launch/call permission, or mutate the user's configuration.

use super::{
    DISCOVERY_TIMEOUT, McpError, McpServerConfig, McpSession, collect_listing,
    config::Target,
    connection::Connection,
    schema,
    transport::{self, CLOSE_TIMEOUT},
};
use crate::{
    TurnCancellation,
    permissions::{EffectivePermissions, NetworkPermission},
};
use serde::Serialize;
use serde_json::Value;
use tokio::runtime::Handle;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct McpProbeTool {
    pub name: String,
    pub schema_supported: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum McpProbeStatus {
    Available,
    Unavailable,
    UnsupportedPlatform,
    PolicyDenied,
    Cancelled,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum McpProbeCleanup {
    NotStarted,
    ProcessGroupReclaimed,
    TransportClosed,
    Unconfirmed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct McpProbeReport {
    pub status: McpProbeStatus,
    pub tools: Vec<McpProbeTool>,
    pub code: Option<&'static str>,
    pub cleanup: McpProbeCleanup,
}

impl McpProbeReport {
    fn failed(error: McpError, cleanup: McpProbeCleanup) -> Self {
        Self {
            status: match error {
                McpError::UnsupportedPlatform => McpProbeStatus::UnsupportedPlatform,
                McpError::LaunchDenied | McpError::AccessDenied
                    if cleanup == McpProbeCleanup::NotStarted =>
                {
                    McpProbeStatus::PolicyDenied
                }
                McpError::Cancelled => McpProbeStatus::Cancelled,
                _ => McpProbeStatus::Unavailable,
            },
            tools: vec![],
            code: Some(error.code()),
            cleanup,
        }
    }
}

impl McpSession {
    /// This entry is for an explicit user operation against an already saved
    /// entry loaded by the host. It deliberately disregards the entry's
    /// enable bit for this discovery only, and never calls a server tool.
    pub async fn probe_saved(
        id: &str,
        config: &McpServerConfig,
        permissions: &EffectivePermissions,
        cancellation: &TurnCancellation,
    ) -> McpProbeReport {
        let endpoint = match config.endpoint(id) {
            Ok(endpoint) => endpoint,
            Err(error) => return McpProbeReport::failed(error, McpProbeCleanup::NotStarted),
        };
        if cancellation.is_cancelled() {
            return McpProbeReport::failed(McpError::Cancelled, McpProbeCleanup::NotStarted);
        }
        if permissions.is_unrestricted() {
            return McpProbeReport::failed(McpError::LaunchDenied, McpProbeCleanup::NotStarted);
        }
        let http = if matches!(endpoint.target, Target::Http(_)) {
            if permissions.network() != NetworkPermission::Allow {
                return McpProbeReport::failed(McpError::AccessDenied, McpProbeCleanup::NotStarted);
            }
            match transport::build_client() {
                Ok(http) => Some(http),
                Err(error) => return McpProbeReport::failed(error, McpProbeCleanup::NotStarted),
            }
        } else {
            None
        };
        let deadline = tokio::time::Instant::now() + DISCOVERY_TIMEOUT;
        let connection = match Connection::open(
            &endpoint.target,
            Some(permissions),
            http.as_ref(),
            &Handle::current(),
            cancellation,
        ) {
            Ok(connection) => connection,
            Err(McpError::CleanupUnconfirmed) => {
                return McpProbeReport::failed(
                    McpError::CleanupUnconfirmed,
                    McpProbeCleanup::Unconfirmed,
                );
            }
            Err(error) => return McpProbeReport::failed(error, McpProbeCleanup::NotStarted),
        };
        let result = tokio::select! {
            biased;
            _ = cancellation.cancelled() => Err(McpError::Cancelled),
            _ = tokio::time::sleep_until(deadline) => Err(McpError::Timeout),
            result = collect_listing(&connection) => result,
        };
        connection.close(false, true);
        let cleanup = tokio::time::timeout(CLOSE_TIMEOUT, connection.wait_closed())
            .await
            .unwrap_or(McpProbeCleanup::Unconfirmed);
        if cleanup == McpProbeCleanup::Unconfirmed {
            return McpProbeReport::failed(McpError::CleanupUnconfirmed, cleanup);
        }
        match result {
            Err(error) => McpProbeReport::failed(error, cleanup),
            Ok(listed) => {
                let tools = listed
                    .into_iter()
                    .map(|tool| McpProbeTool {
                        name: tool.name.to_string(),
                        schema_supported: schema::check(&Value::Object(
                            (*tool.input_schema).clone(),
                        ))
                        .is_ok(),
                    })
                    .collect();
                McpProbeReport {
                    status: McpProbeStatus::Available,
                    tools,
                    code: None,
                    cleanup,
                }
            }
        }
    }
}
