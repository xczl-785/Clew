use super::McpError;
use serde::{Deserialize, Deserializer, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
};
use url::{Host, Url};

pub(super) const MAX_SERVERS: usize = 8;
pub(super) const MAX_ALLOWLIST: usize = 32;

/// Only the application configuration owner supplies this value. It does not grant permission.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct McpConfig {
    #[serde(default, deserialize_with = "unique_servers")]
    pub servers: BTreeMap<String, McpServerConfig>,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct McpServerConfig {
    #[serde(default)]
    pub enabled: bool,
    pub transport: McpTransport,
    pub url: String,
    #[serde(default)]
    pub enabled_tools: Vec<String>,
}

impl fmt::Debug for McpServerConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Endpoint paths can contain opaque identifiers; not part of diagnostics.
        f.debug_struct("McpServerConfig")
            .field("enabled", &self.enabled)
            .field("transport", &self.transport)
            .finish_non_exhaustive()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum McpTransport {
    StreamableHttp,
}

pub(super) struct Endpoint {
    pub id: String,
    pub url: Url,
    pub allowed: BTreeSet<String>,
}

fn unique_servers<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<BTreeMap<String, McpServerConfig>, D::Error> {
    struct Unique;
    impl<'de> serde::de::Visitor<'de> for Unique {
        type Value = BTreeMap<String, McpServerConfig>;

        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("a bounded MCP server map with unique identities")
        }

        fn visit_map<A: serde::de::MapAccess<'de>>(
            self,
            mut map: A,
        ) -> Result<Self::Value, A::Error> {
            let mut result = BTreeMap::new();
            while let Some((key, value)) = map.next_entry()? {
                if result.len() >= MAX_SERVERS || result.insert(key, value).is_some() {
                    return Err(serde::de::Error::custom(
                        "duplicate or too many MCP server identities",
                    ));
                }
            }
            Ok(result)
        }
    }
    deserializer.deserialize_map(Unique)
}

fn valid_name(value: &str, max: usize) -> bool {
    !value.is_empty()
        && value.len() <= max
        && value.as_bytes()[0].is_ascii_alphanumeric()
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_.-".contains(&b))
}

pub(super) fn valid_tool_name(value: &str) -> bool {
    valid_name(value, 128)
}

fn endpoint(raw: &str) -> Result<Url, McpError> {
    if raw.len() > 2048
        || raw
            .bytes()
            .any(|b| b.is_ascii_whitespace() || b.is_ascii_control() || b == b'\\')
    {
        return Err(McpError::InvalidConfig);
    }
    let (scheme, rest) = raw.split_once("://").ok_or(McpError::InvalidConfig)?;
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let url = Url::parse(raw).map_err(|_| McpError::InvalidConfig)?;
    if authority.is_empty()
        || authority.contains('@')
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
        || url.port() == Some(0)
    {
        return Err(McpError::InvalidConfig);
    }
    match (scheme, url.host()) {
        ("https", Some(_)) => Ok(url),
        ("http", Some(Host::Ipv4(ip))) if ip.is_loopback() => {
            // URL normalizes legacy octal, hexadecimal, and single-integer IPv4 forms.
            // Only an explicit dotted-decimal literal is allowed for cleartext.
            if authority.split(':').next() == Some(ip.to_string().as_str()) {
                Ok(url)
            } else {
                Err(McpError::InvalidConfig)
            }
        }
        ("http", Some(Host::Ipv6(ip))) if ip.is_loopback() => Ok(url),
        _ => Err(McpError::InvalidConfig),
    }
}

impl McpConfig {
    pub fn validate(&self) -> Result<(), McpError> {
        self.endpoints().map(|_| ())
    }

    pub fn has_enabled_servers(&self) -> bool {
        self.servers.values().any(|server| server.enabled)
    }

    pub(super) fn endpoints(&self) -> Result<Vec<Endpoint>, McpError> {
        if self.servers.len() > MAX_SERVERS {
            return Err(McpError::InvalidConfig);
        }
        let mut endpoints = Vec::new();
        for (id, server) in &self.servers {
            let url = endpoint(&server.url)?;
            if !valid_name(id, 32)
                || server.enabled_tools.len() > MAX_ALLOWLIST
                || (server.enabled && server.enabled_tools.is_empty())
                || server
                    .enabled_tools
                    .iter()
                    .any(|name| !valid_tool_name(name))
            {
                return Err(McpError::InvalidConfig);
            }
            let allowed = server
                .enabled_tools
                .iter()
                .cloned()
                .collect::<BTreeSet<_>>();
            if allowed.len() != server.enabled_tools.len() {
                return Err(McpError::InvalidConfig);
            }
            if server.enabled {
                endpoints.push(Endpoint {
                    id: id.clone(),
                    url,
                    allowed,
                });
            }
        }
        Ok(endpoints)
    }
}

pub(super) fn alias(server: &str, tool: &str) -> String {
    // No ambiguous delimiters: names containing "__" or needing cleanup use a separate
    // hash-only variant, in a namespace unreachable by the plain delimited spelling.
    let plain = |value: &str| {
        !value.contains("__")
            && !value.starts_with('_')
            && !value.ends_with('_')
            && value
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
    };
    if 7 + server.len() + tool.len() <= 64 && plain(server) && plain(tool) {
        return format!("mcp__{server}__{tool}");
    }
    let digest = ring::digest::digest(
        &ring::digest::SHA256,
        format!("{server}\0{tool}").as_bytes(),
    );
    let hex: String = digest.as_ref()[..20]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    format!("mcp__h_{hex}")
}
