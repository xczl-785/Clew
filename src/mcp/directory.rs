//! Safe summary of the catalog owned by this Session, not a second source of
//! tool authorization. Keep transport details and tool schemas out of it.

use super::{McpError, McpGitHubToolset, McpPluginHeaders, McpSession};
use ring::digest;
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, sync::Arc};

/// The application may describe an installed service that cannot yet be
/// admitted (for example, a first GitHub sign-in). It cannot grant a binding.
#[doc(hidden)]
pub type McpDirectoryHintsSource = Arc<dyn Fn() -> Vec<McpServiceDirectoryEntry> + Send + Sync>;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Status {
    Pending,
    Ready,
    Partial,
    AuthenticationRequired,
    AuthenticationUnavailable,
    InsufficientScope,
    Unavailable,
}

/// Maximum Unicode scalar values for a trusted single-line MCP service description.
pub const MAX_SERVICE_DESCRIPTION_CHARS: usize = 200;
/// Maximum UTF-8 byte length for a trusted single-line MCP service description.
pub const MAX_SERVICE_DESCRIPTION_BYTES: usize = 256;

/// Returns whether a trusted service description satisfies the single-line,
/// bounded, control-free contract.
pub fn valid_service_description(value: &str) -> bool {
    !value.is_empty()
        && value.trim() == value
        && value.len() <= MAX_SERVICE_DESCRIPTION_BYTES
        && value.chars().count() <= MAX_SERVICE_DESCRIPTION_CHARS
        && !value.chars().any(char::is_control)
}

/// Normalize trusted plugin/config metadata into a single-line bounded
/// description. Returns `None` if empty after stripping whitespace/control chars.
pub fn normalize_service_description(raw: &str) -> Option<String> {
    let mut normalized = String::new();
    let mut pending_space = false;
    for ch in raw.chars() {
        if ch.is_whitespace() {
            if !normalized.is_empty() {
                pending_space = true;
            }
            continue;
        }
        if ch.is_control() {
            continue;
        }
        if pending_space {
            normalized.push(' ');
            pending_space = false;
        }
        normalized.push(ch);
    }
    if normalized.is_empty() {
        return None;
    }
    if valid_service_description(&normalized) {
        return Some(normalized);
    }
    // Truncate cleanly on a UTF-8 char boundary with ellipsis within both limits.
    const ELLIPSIS: char = '…';
    let max_chars = MAX_SERVICE_DESCRIPTION_CHARS - 1;
    let max_bytes = MAX_SERVICE_DESCRIPTION_BYTES - ELLIPSIS.len_utf8();
    let mut truncated = String::new();
    let mut chars = 0usize;
    for ch in normalized.chars() {
        if chars >= max_chars || truncated.len() + ch.len_utf8() > max_bytes {
            break;
        }
        truncated.push(ch);
        chars += 1;
    }
    let trimmed = truncated.trim_end();
    if trimmed.is_empty() {
        return None;
    }
    let mut out = trimmed.to_owned();
    out.push(ELLIPSIS);
    debug_assert!(valid_service_description(&out));
    Some(out)
}

#[doc(hidden)]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct McpServiceDirectoryEntry {
    pub server: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    description: Option<String>,
    status: Status,
    selected_tools: usize,
    available_tools: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    catalog_revision: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    toolsets: Vec<McpGitHubToolset>,
    #[serde(skip_serializing_if = "Option::is_none")]
    read_only: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    account_lookup_available: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    code: Option<McpError>,
}

impl McpServiceDirectoryEntry {
    pub(crate) fn is_unspecific(&self) -> bool {
        matches!(self.status, Status::Pending | Status::Unavailable)
    }

    pub fn description(&self) -> Option<&str> {
        self.description.as_deref()
    }

    pub fn with_description(mut self, description: Option<String>) -> Self {
        self.description = description;
        self
    }

    pub(crate) fn clear_description(&mut self) {
        self.description = None;
    }

    #[doc(hidden)]
    pub fn authentication_required(
        server: &str,
        selected_tools: usize,
        headers: Option<&McpPluginHeaders>,
    ) -> Option<Self> {
        (Self::valid_server(server) && (selected_tools > 0 || headers.is_none())).then(|| {
            Self::new(
                server,
                None,
                selected_tools,
                headers,
                None,
                Status::AuthenticationRequired,
                Some(McpError::AuthRequired),
            )
        })
    }

    pub(crate) fn valid_server(server: &str) -> bool {
        super::config::valid_name(server, 32)
    }

    pub(crate) fn is_valid(&self) -> bool {
        let github_scope = !self.toolsets.is_empty();
        Self::valid_server(&self.server)
            && self
                .description
                .as_deref()
                .is_none_or(valid_service_description)
            && self.available_tools <= self.selected_tools
            && (self.catalog_revision.is_some() == (self.available_tools > 0))
            && self.catalog_revision.as_deref().is_none_or(|revision| {
                revision.len() == 24
                    && revision
                        .bytes()
                        .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
            })
            && self.toolsets.len() <= 3
            && !self
                .toolsets
                .iter()
                .enumerate()
                .any(|(i, set)| self.toolsets[..i].contains(set))
            && self.read_only.is_some() == github_scope
            && self.account_lookup_available.is_some() == github_scope
            && (self.account_lookup_available != Some(true) || self.available_tools > 0)
            && match self.status {
                Status::Ready => self.available_tools == self.selected_tools && self.code.is_none(),
                Status::Partial => {
                    self.available_tools > 0
                        && (self.available_tools < self.selected_tools || self.code.is_some())
                }
                Status::Pending => self.available_tools == 0 && self.code.is_none(),
                Status::AuthenticationRequired => {
                    self.available_tools == 0 && self.code == Some(McpError::AuthRequired)
                }
                Status::AuthenticationUnavailable => {
                    self.available_tools == 0 && self.code == Some(McpError::AuthUnavailable)
                }
                Status::InsufficientScope => {
                    self.available_tools == 0 && self.code == Some(McpError::InsufficientScope)
                }
                Status::Unavailable => self.available_tools == 0,
            }
    }

    fn new(
        server: &str,
        description: Option<String>,
        selected_tools: usize,
        headers: Option<&McpPluginHeaders>,
        published: Option<&Published>,
        status: Status,
        error: Option<McpError>,
    ) -> Self {
        Self {
            server: server.to_owned(),
            description,
            status,
            selected_tools,
            available_tools: published.map_or(0, |p| p.count),
            catalog_revision: published.map(Published::revision),
            toolsets: headers.map_or_else(Vec::new, |h| h.toolsets.clone()),
            read_only: headers.map(|h| h.readonly),
            account_lookup_available: headers.map(|_| published.is_some_and(|p| p.has_get_me)),
            code: error,
        }
    }
}

/// Fingerprint the semantic declaration once per discovery. Reconnecting to
/// the same schema is not a change; never include credentials, endpoint URLs,
/// approvals, leases, or the session/binding identity.
pub(super) fn descriptor_revision(spec: &crate::ToolSpec) -> [u8; 32] {
    let descriptor = serde_json::to_vec(&(spec.name(), spec.description(), spec.parameters()))
        .expect("validated JSON tool schema");
    digest::digest(&digest::SHA256, &descriptor)
        .as_ref()
        .try_into()
        .expect("SHA-256 yields 32 bytes")
}

struct Published {
    count: usize,
    has_get_me: bool,
    hash: digest::Context,
}

impl Default for Published {
    fn default() -> Self {
        Self {
            count: 0,
            has_get_me: false,
            hash: digest::Context::new(&digest::SHA256),
        }
    }
}

impl Published {
    fn revision(&self) -> String {
        // Diagnostic, not an authorization token. Twelve bytes keeps the
        // model-facing status small while avoiding noisy same-count updates.
        self.hash.clone().finish().as_ref()[..12]
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect()
    }
}

impl McpSession {
    /// Describes only this owner's current selection and successfully published
    /// tools. A disabled, removed or resources-only service has no tool-directory
    /// row. No live operation or credential read is performed.
    pub(crate) fn service_directory(&self) -> Vec<McpServiceDirectoryEntry> {
        use super::config::Target;
        let state = self.0.state.lock().unwrap();
        if self.0.stopped.is_cancelled() {
            return Vec::new();
        }
        let mut published = BTreeMap::<&str, Published>::new();
        // BTreeMap alias ordering makes this stable across provider page order.
        for tool in state.tools.values() {
            let summary = published.entry(tool.server_id()).or_default();
            summary.count += 1;
            summary.has_get_me |= tool.tool_name() == "get_me";
            summary.hash.update(&tool.0.descriptor_revision);
        }
        // A fixed owner has immutable endpoints. A reloadable owner reports
        // its adopted set only; once refreshed this can legitimately be empty.
        let endpoints = if state.live.pinned.is_some() {
            &state.live.endpoints
        } else {
            &self.0.endpoints
        };
        endpoints
            .iter()
            .filter(|endpoint| endpoint.discovers_tools())
            .filter_map(|endpoint| {
                let headers = match &endpoint.target {
                    Target::Http { headers, .. } | Target::BearerHttp { headers, .. } => {
                        headers.as_ref()
                    }
                    _ => None,
                };
                let open = state
                    .connections
                    .get(&endpoint.id)
                    .is_some_and(|connection| connection.is_open());
                let error = state.server_errors.get(&endpoint.id).copied();
                let auth_blocked = matches!(
                    error,
                    Some(
                        McpError::AuthRequired
                            | McpError::AuthUnavailable
                            | McpError::InsufficientScope
                    )
                );
                let active = if open && !auth_blocked {
                    published.get(endpoint.id.as_str())
                } else {
                    None
                };
                let available = active.map_or(0, |p| p.count);
                // When the explicit exclusions consume the whole advertised
                // set, leave no tool-directory entry for this service.
                if endpoint.denied.as_ref().is_some_and(|d| !d.is_empty())
                    && available == 0
                    && (error == Some(McpError::NoMatchingTools)
                        || (open && error.is_none() && state.result.is_some()))
                {
                    return None;
                }
                let selected = if endpoint.denied.is_some() {
                    available
                } else {
                    endpoint.allowed.len()
                };
                let status = match error {
                    Some(McpError::AuthRequired) => Status::AuthenticationRequired,
                    Some(McpError::AuthUnavailable) => Status::AuthenticationUnavailable,
                    Some(McpError::InsufficientScope) => Status::InsufficientScope,
                    _ if open && error.is_none() && available > 0 && available == selected => {
                        Status::Ready
                    }
                    _ if open && available != 0 => Status::Partial,
                    _ if error.is_none() && state.result.is_none() => Status::Pending,
                    _ => Status::Unavailable,
                };
                Some(McpServiceDirectoryEntry::new(
                    &endpoint.id,
                    endpoint.description.clone(),
                    selected,
                    headers,
                    active,
                    status,
                    error,
                ))
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mcp::McpConfig;
    use serde_json::{Value, json};

    #[test]
    fn tool_directory_separates_scope_auth_and_disabled_services_without_secrets() {
        let config: McpConfig = serde_json::from_value(json!({"servers":{
            "clew_github":{
                "enabled":true,"owner":"plugin:github","transport":"streamable_http",
                "url":"https://api.githubcopilot.com/mcp/",
                "enabled_tools":["issue_read","get_me"],
                "plugin_headers":{"readonly":true,"toolsets":["issues"]}
            },
            "disabled":{
                "enabled":false,"transport":"streamable_http",
                "url":"https://hidden.invalid","enabled_tools":["do_not_announce"]
            },
            "only_resources":{
                "enabled":true,"transport":"streamable_http",
                "url":"https://resources.invalid","allow_resources":true
            }
        }}))
        .unwrap();
        let owner = McpSession::new(config).unwrap();
        let expect = |status, code: Option<&str>| {
            let view = serde_json::to_value(owner.service_directory()).unwrap();
            assert_eq!(view.as_array().unwrap().len(), 1);
            let row = &view[0];
            assert_eq!(row["server"], "clew_github");
            assert_eq!(row["selected_tools"], 2);
            assert_eq!(row["available_tools"], 0);
            assert_eq!(row["toolsets"], json!(["issues"]));
            assert_eq!(row["account_lookup_available"], false);
            assert_eq!(row["status"], status);
            assert_eq!(row["code"], code.map_or(Value::Null, |c| json!(c)));
            let wire = view.to_string();
            assert!(!wire.contains("githubcopilot") && !wire.contains("hidden.invalid"));
        };
        expect("pending", None);
        owner
            .0
            .state
            .lock()
            .unwrap()
            .server_errors
            .insert("clew_github".into(), McpError::AuthRequired);
        expect("authentication_required", Some("auth_required"));
        owner
            .0
            .state
            .lock()
            .unwrap()
            .server_errors
            .insert("clew_github".into(), McpError::InsufficientScope);
        expect("insufficient_scope", Some("insufficient_scope"));
        owner.revoke();
        assert!(owner.service_directory().is_empty());
    }

    #[test]
    fn service_description_validation_and_projection_enforce_bounds_and_compat() {
        // Legacy JSON without description still deserializes and stays valid.
        let legacy = json!({
            "server": "legacy_srv",
            "status": "pending",
            "selected_tools": 1,
            "available_tools": 0
        });
        let entry: McpServiceDirectoryEntry = serde_json::from_value(legacy).unwrap();
        assert!(entry.is_valid());
        assert_eq!(entry.description(), None);
        assert!(
            !serde_json::to_string(&entry)
                .unwrap()
                .contains("description")
        );

        // Valid single-line description round-trips cleanly.
        let with_desc = entry
            .clone()
            .with_description(Some("Trusted local service summary.".into()));
        assert!(with_desc.is_valid());
        assert_eq!(
            with_desc.description(),
            Some("Trusted local service summary.")
        );

        // Invalid descriptions (empty, untrimmed, multiline, control char, too long) fail validation.
        for bad in [
            "".to_owned(),
            " leading".to_owned(),
            "trailing ".to_owned(),
            "line1\nline2".to_owned(),
            "line1\rline2".to_owned(),
            "tab\there".to_owned(),
            "a".repeat(MAX_SERVICE_DESCRIPTION_CHARS + 1),
            "中".repeat(90), // 90 chars < 200, but 270 UTF-8 bytes > 256
        ] {
            let candidate = entry.clone().with_description(Some(bad.clone()));
            assert!(!candidate.is_valid(), "should reject {bad:?}");
        }

        // Normalization collapses whitespace/newlines and truncates within both char and byte bounds.
        let normalized = normalize_service_description("  Hello\n\tworld  \r\n  ").unwrap();
        assert_eq!(normalized, "Hello world");
        assert!(valid_service_description(&normalized));

        let long_cjk = "测试".repeat(100);
        let bounded = normalize_service_description(&long_cjk).unwrap();
        assert!(valid_service_description(&bounded));
        assert!(bounded.ends_with('…'));

        // Built-in plugin config projects its trusted catalog description; manual config
        // projects configured description and rejects invalid descriptions.
        let config: McpConfig = serde_json::from_value(json!({"servers":{
            "clew_github":{
                "enabled":true,"owner":"plugin:github","transport":"streamable_http",
                "url":"https://api.githubcopilot.com/mcp/",
                "enabled_tools":["issue_read","get_me"],
                "plugin_headers":{"readonly":true,"toolsets":["issues"]}
            },
            "custom_srv":{
                "enabled":true,"transport":"streamable_http",
                "url":"https://custom.example/mcp",
                "description":"Internal issue tracker",
                "enabled_tools":["lookup"]
            }
        }}))
        .unwrap();
        let owner = McpSession::new(config).unwrap();
        let rows = owner.service_directory();
        let github = rows.iter().find(|r| r.server == "clew_github").unwrap();
        assert_eq!(
            github.description(),
            Some("Work with GitHub repositories, issues, and pull requests.")
        );
        assert!(github.is_valid());
        let custom = rows.iter().find(|r| r.server == "custom_srv").unwrap();
        assert_eq!(custom.description(), Some("Internal issue tracker"));
        assert!(custom.is_valid());

        let invalid: McpConfig = serde_json::from_value(json!({"servers":{
            "bad_desc":{
                "enabled":true,"transport":"streamable_http",
                "url":"https://custom.example/mcp",
                "description":"multiline\nnot allowed",
                "enabled_tools":["lookup"]
            }
        }}))
        .unwrap();
        assert!(invalid.validate().is_ok());
        assert!(invalid.servers["bad_desc"].endpoint("bad_desc").is_err());
        // An invalid description never enters the model-facing directory.
        assert!(
            McpSession::new(invalid)
                .unwrap()
                .service_directory()
                .is_empty()
        );
    }
}
