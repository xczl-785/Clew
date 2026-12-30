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
        if usable == 0 {
            Some("McpInvalidSchema")
        } else if usable < selected.len() {
            Some("McpPartialTools")
        } else {
            None
        }
    }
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
            let http = if endpoint.target.needs_public_client() {
                oauth::build_resource_client(None).map_err(|_| McpError::AuthUnavailable)
            } else if endpoint.target.uses_catalog_proxy() {
                transport::build_catalog_client()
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
                collect_listing(&connection, negotiated.bytes).await?
            } else {
                Vec::new()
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
            Err(error) => McpProbeReport::failed(error, cleanup),
            Ok((listed, resources)) => {
                let tools = listed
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
                    .collect();
                McpProbeReport {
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
    fn fixed_proxy_profile_requires_builtin_owner_identity_and_exact_endpoint() {
        let catalog = crate::plugins::by_id("context7").unwrap();
        let build = |owner, url: &str| McpServerConfig {
            denied_tools: None,
            owner,
            enabled: true,
            transport: McpTransport::StreamableHttp,
            url: url.to_owned(),
            description: None,
            enabled_tools: vec!["query-docs".to_owned()],
            plugin_headers: None,
            allow_resources: false,
        };
        let owned = McpOwner::Plugin(catalog.id.into());
        assert!(
            build(owned.clone(), catalog.endpoint)
                .endpoint(catalog.server)
                .unwrap()
                .target
                .uses_catalog_proxy()
        );
        assert!(
            !build(owned, "http://127.0.0.1:3000/mcp")
                .endpoint(catalog.server)
                .unwrap()
                .target
                .uses_catalog_proxy()
        );
        assert!(
            !build(McpOwner::Manual, catalog.endpoint)
                .endpoint("manual")
                .unwrap()
                .target
                .uses_catalog_proxy()
        );
        let unknown = build(
            McpOwner::ExternalPlugin("fixture".into()),
            "https://external.example/mcp",
        )
        .endpoint("external")
        .unwrap();
        assert!(!unknown.target.uses_catalog_proxy());
        assert!(unknown.target.needs_public_client());

        let notion = crate::plugins::by_id("notion").unwrap();
        for (owner, trusted) in [
            (McpOwner::Plugin(notion.id.into()), true),
            (McpOwner::Manual, false),
            (McpOwner::ExternalPlugin("notion".into()), false),
        ] {
            let mut row = build(owner, notion.endpoint);
            row.transport = McpTransport::OAuthHttp(Default::default());
            let target = row.endpoint(notion.server).unwrap().target;
            assert_eq!(target.uses_catalog_proxy(), trusted);
            assert_eq!(target.needs_public_client(), !trusted);
        }
    }

    #[test]
    fn external_destination_is_https_public_by_construction_even_for_a_disabled_probe() {
        let mut row = McpServerConfig {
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
        assert!(endpoint.target.needs_public_client());
        for endpoint in [
            "http://127.0.0.1/mcp",
            "https://127.0.0.1/mcp",
            "https://mcp.local/api",
        ] {
            row.url = endpoint.into();
            assert!(row.endpoint("reader").is_err());
        }

        row.url = "https://api.example.test/mcp".into();
        row.transport = McpTransport::BearerHttp("mcp-bearer-fixture".into());
        assert!(row.endpoint("reader").unwrap().target.needs_public_client());
        // The same client hardening is not retrofitted onto unrelated manual services.
        row.owner = McpOwner::Manual;
        assert!(!row.endpoint("reader").unwrap().target.needs_public_client());
    }
}
