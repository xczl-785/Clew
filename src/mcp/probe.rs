//! A one-owner, explicit probe of the exact saved entry. It does not publish a
//! ToolSpec, grant launch/call permission, or mutate the user's configuration.

use super::{
    McpError, McpServerConfig, McpSession, collect_listing,
    config::Target,
    connection::Connection,
    discovery_timeout,
    oauth::{self, OAuthAuthContext},
    schema,
    transport::{self, CLOSE_TIMEOUT},
};
use crate::{TurnCancellation, permissions::EffectivePermissions};
use serde::Serialize;
use serde_json::Value;
use std::sync::Arc;
use tokio::runtime::Handle;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct McpProbeTool {
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    pub schema_supported: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub schema_diagnostic: Option<schema::SchemaDiagnostic>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum McpProbeStatus {
    Available,
    Unavailable,
    UnsupportedPlatform,
    PolicyDenied,
    Cancelled,
    NeedsAuthorization,
    InsufficientScope,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum McpProbeCleanup {
    NotStarted,
    ProcessGroupReclaimed,
    TransportClosed,
    Unconfirmed,
}

/// The actual negotiated declaration, not opt-in, directory contents or auth status.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum McpResourceCapability {
    Advertised,
    NotAdvertised,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct McpProbeReport {
    /// Bounded, redacted stderr from an explicit local diagnostic only. Never logged.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stderr_tail: Option<String>,
    pub status: McpProbeStatus,
    pub tools: Vec<McpProbeTool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resources: Option<McpResourceCapability>,
    pub code: Option<&'static str>,
    pub cleanup: McpProbeCleanup,
}

impl McpProbeReport {
    /// Same selected-tool admission as runtime: skip incompatible tools, never
    /// publish unselected names, distinguish a missing name from an invalid schema.
    pub fn selected_diagnostic(&self, selected: &[String]) -> Option<&'static str> {
        if self.status != McpProbeStatus::Available {
            return self.code;
        }
        let matched: Vec<_> = self
            .tools
            .iter()
            .filter(|t| selected.contains(&t.name))
            .collect();
        if matched.is_empty() {
            return Some("McpNoMatchingTools");
        }
        let usable = matched.iter().filter(|t| t.schema_supported).count();
        if matched.iter().all(|t| {
            t.schema_diagnostic
                .as_ref()
                .is_some_and(|d| d.code == "duplicate_tool_name")
        }) {
            Some(McpError::Catalog.code())
        } else if usable == 0 {
            Some("McpInvalidSchema")
        } else if usable < selected.len() {
            Some("McpPartialTools")
        } else {
            None
        }
    }
    fn failed(error: McpError, cleanup: McpProbeCleanup) -> Self {
        Self {
            stderr_tail: None,
            status: match error {
                McpError::UnsupportedPlatform => McpProbeStatus::UnsupportedPlatform,
                McpError::LaunchDenied | McpError::AccessDenied
                    if cleanup == McpProbeCleanup::NotStarted =>
                {
                    McpProbeStatus::PolicyDenied
                }
                McpError::Cancelled => McpProbeStatus::Cancelled,
                McpError::AuthRequired => McpProbeStatus::NeedsAuthorization,
                McpError::InsufficientScope => McpProbeStatus::InsufficientScope,
                _ => McpProbeStatus::Unavailable,
            },
            tools: vec![],
            resources: None,
            code: Some(error.code()),
            cleanup,
        }
    }
}

impl McpSession {
    /// This entry is for an explicit user operation against an already saved
    /// entry loaded by the host. It deliberately disregards the entry's
    /// enable bit for this discovery only, and never calls a server tool.
    /// HTTP discovery needs no repository permission snapshot; a local
    /// process still requires a restricted snapshot for its launch.
    pub async fn probe_saved(
        id: &str,
        config: &McpServerConfig,
        permissions: Option<&EffectivePermissions>,
        cancellation: &TurnCancellation,
    ) -> McpProbeReport {
        Self::probe_with_context(id, config, permissions, None, cancellation).await
    }

    pub async fn probe_saved_with_auth(
        id: &str,
        config: &McpServerConfig,
        permissions: Option<&EffectivePermissions>,
        auth: Arc<dyn OAuthAuthContext>,
        cancellation: &TurnCancellation,
    ) -> McpProbeReport {
        Self::probe_with_context(id, config, permissions, Some(auth), cancellation).await
    }

    async fn probe_with_context(
        id: &str,
        config: &McpServerConfig,
        permissions: Option<&EffectivePermissions>,
        auth: Option<Arc<dyn OAuthAuthContext>>,
        cancellation: &TurnCancellation,
    ) -> McpProbeReport {
        let endpoint = match config.endpoint(id) {
            Ok(endpoint) => endpoint,
            Err(error) => return McpProbeReport::failed(error, McpProbeCleanup::NotStarted),
        };
        if cancellation.is_cancelled() {
            return McpProbeReport::failed(McpError::Cancelled, McpProbeCleanup::NotStarted);
        }
        if permissions.is_some_and(EffectivePermissions::is_unrestricted) {
            return McpProbeReport::failed(McpError::LaunchDenied, McpProbeCleanup::NotStarted);
        }
        let http = if endpoint.target.is_http() {
            if matches!(endpoint.target, Target::OAuthHttp { .. }) && auth.is_none() {
                return McpProbeReport::failed(McpError::AuthRequired, McpProbeCleanup::NotStarted);
            }
            let http = if endpoint.target.requires_https_client() {
                oauth::build_resource_client().map_err(|_| McpError::AuthUnavailable)
            } else {
                transport::build_client().map(super::http_route::WireClient::from)
            };
            match http {
                Ok(http) => Some(http),
                Err(error) => return McpProbeReport::failed(error, McpProbeCleanup::NotStarted),
            }
        } else {
            None
        };
        let deadline = tokio::time::Instant::now() + discovery_timeout(&endpoint.target);
        let mut connection = match Connection::open(
            &endpoint.target,
            permissions,
            http.as_ref(),
            auth.as_ref(),
            &Handle::current(),
            cancellation,
            false,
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
        connection.observe_probe_challenge();
        let inspect = async {
            let negotiated = connection.initialize().await?;
            let tools = if negotiated.tools {
                collect_listing(&connection, negotiated.bytes, None).await?
            } else {
                super::ToolListing::default()
            };
            Ok((tools, negotiated.resources))
        };
        let result = tokio::select! {
            biased;
            _ = cancellation.cancelled() => Err(McpError::Cancelled),
            _ = tokio::time::sleep_until(deadline) => Err(McpError::Timeout),
            result = inspect => result,
        };
        connection.close(false, true);
        let cleanup = tokio::time::timeout(CLOSE_TIMEOUT, connection.wait_closed())
            .await
            .unwrap_or(McpProbeCleanup::Unconfirmed);
        if cleanup == McpProbeCleanup::Unconfirmed {
            return McpProbeReport::failed(McpError::CleanupUnconfirmed, cleanup);
        }
        match result {
            Err(error) => {
                let mut report = McpProbeReport::failed(error, cleanup);
                report.stderr_tail = connection.stderr_diagnostic();
                report
            }
            Ok((listed, resources)) => {
                let tools = listed
                    .tools
                    .into_iter()
                    .map(|tool| {
                        let schema_diagnostic =
                            schema::compile_detailed(&Value::Object((*tool.input_schema).clone()))
                                .err();
                        McpProbeTool {
                            name: tool.name.to_string(),
                            description: tool.description.map(|s| s.to_string()),
                            schema_supported: schema_diagnostic.is_none(),
                            schema_diagnostic,
                        }
                    })
                    .chain(listed.duplicates.into_iter().map(|name| McpProbeTool {
                        name,
                        description: None,
                        schema_supported: false,
                        schema_diagnostic: Some(schema::SchemaDiagnostic {
                            code: "duplicate_tool_name",
                            path: "/name".to_owned(),
                        }),
                    }))
                    .collect();
                McpProbeReport {
                    stderr_tail: None,
                    status: McpProbeStatus::Available,
                    tools,
                    resources: Some(if resources {
                        McpResourceCapability::Advertised
                    } else {
                        McpResourceCapability::NotAdvertised
                    }),
                    code: None,
                    cleanup,
                }
            }
        }
    }
}

#[cfg(test)]
mod external_tests {
    use super::*;
    use crate::mcp::{McpOwner, McpTransport};

    #[test]
    fn builtin_and_external_https_services_share_host_routing() {
        let entry = crate::plugins::by_id("notion").unwrap();
        for owner in [
            McpOwner::Plugin(entry.id.into()),
            McpOwner::Manual,
            McpOwner::ExternalPlugin("notion".into()),
        ] {
            let row = McpServerConfig {
                trust_read_only_hints: false,
                invalid_config: None,
                denied_tools: None,
                owner,
                enabled: true,
                transport: McpTransport::OAuthHttp(Default::default()),
                url: entry.endpoint.into(),
                description: None,
                enabled_tools: vec!["notion-fetch".into()],
                plugin_headers: None,
                allow_resources: false,
            };
            assert!(
                row.endpoint(entry.server)
                    .unwrap()
                    .target
                    .requires_https_client()
            );
        }
    }

    #[test]
    fn external_destination_allows_https_or_explicit_http_loopback_even_for_a_disabled_probe() {
        let mut row = McpServerConfig {
            trust_read_only_hints: false,
            invalid_config: None,
            denied_tools: None,
            owner: McpOwner::ExternalPlugin("catalog-reader".into()),
            enabled: false,
            transport: McpTransport::StreamableHttp,
            url: "https://api.example.test/mcp".into(),
            description: None,
            enabled_tools: vec![],
            plugin_headers: None,
            allow_resources: false,
        };
        let endpoint = row.endpoint("reader").unwrap();
        assert!(endpoint.target.requires_https_client());
        for denied in ["http://192.168.1.3/mcp", "http://mcp.example.test/mcp"] {
            row.url = denied.into();
            assert!(row.endpoint("reader").is_err());
        }
        for endpoint in [
            "https://127.0.0.1/mcp",
            "https://mcp.local/api",
            "http://127.0.0.1/mcp",
            "http://[::1]/mcp",
            "http://localhost/mcp",
        ] {
            row.url = endpoint.into();
            assert!(
                row.endpoint("reader")
                    .unwrap()
                    .target
                    .requires_https_client()
            );
        }

        row.url = "https://api.example.test/mcp".into();
        row.transport = McpTransport::BearerHttp("mcp-bearer-fixture".into());
        assert!(
            row.endpoint("reader")
                .unwrap()
                .target
                .requires_https_client()
        );
        // The same client hardening is not retrofitted onto unrelated manual services.
        row.owner = McpOwner::Manual;
        assert!(
            !row.endpoint("reader")
                .unwrap()
                .target
                .requires_https_client()
        );
    }
}
