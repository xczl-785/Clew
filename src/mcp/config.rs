use super::{
    McpError,
    google::{self, GoogleBinding},
    oauth::{OAuthBinding, OAuthConfig},
};
use crate::plugins::{self, SettingsKind};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
    path::{Component, Path},
};
use url::{Host, Url};

/// Only the application configuration owner supplies this value. It does not grant permission.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpConfig {
    #[serde(default, deserialize_with = "unique_servers")]
    pub servers: BTreeMap<String, McpServerConfig>,
}

#[derive(Clone, Default, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub enum McpOwner {
    #[default]
    Manual,
    Plugin(String),
    ExternalPlugin(String),
}

impl McpOwner {
    pub fn is_manual(&self) -> bool {
        *self == Self::Manual
    }

    // A manual or external row cannot gain catalog identity from the server name or URL.
    pub(super) fn catalog_entry(&self, id: &str, url: &str) -> Option<&'static plugins::Builtin> {
        let Self::Plugin(name) = self else {
            return None;
        };
        plugins::by_id(name).filter(|entry| {
            entry.server == id && !entry.endpoint.is_empty() && entry.endpoint == url
        })
    }
}

impl TryFrom<String> for McpOwner {
    type Error = &'static str;
    fn try_from(value: String) -> Result<Self, Self::Error> {
        if value == "manual" {
            return Ok(Self::Manual);
        }
        if let Some(id) = value.strip_prefix("external-plugin:") {
            return plugins::external::valid_id(id)
                .then(|| Self::ExternalPlugin(id.to_owned()))
                .ok_or("invalid external MCP plugin identity");
        }
        let id = value.strip_prefix("plugin:").ok_or("invalid MCP owner")?;
        if !valid_name(id, 32) || id.bytes().any(|b| b.is_ascii_uppercase() || b == b'_') {
            return Err("invalid MCP plugin identity");
        }
        Ok(Self::Plugin(id.to_owned()))
    }
}
impl From<McpOwner> for String {
    fn from(value: McpOwner) -> Self {
        match value {
            McpOwner::Manual => "manual".into(),
            McpOwner::Plugin(id) => format!("plugin:{id}"),
            McpOwner::ExternalPlugin(id) => format!("external-plugin:{id}"),
        }
    }
}

/// Non-secret options translated into a fixed pair of GitHub MCP headers.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct McpPluginHeaders {
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub custom: BTreeMap<String, String>,
    pub readonly: bool,
    pub toolsets: Vec<McpGitHubToolset>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum McpGitHubToolset {
    Repos,
    Issues,
    PullRequests,
}

impl McpGitHubToolset {
    pub(super) fn name(self) -> &'static str {
        match self {
            Self::Repos => "repos",
            Self::Issues => "issues",
            Self::PullRequests => "pull_requests",
        }
    }
}

impl McpPluginHeaders {
    fn valid(&self) -> bool {
        !self.toolsets.is_empty()
            && self.toolsets.len() <= 3
            && self.toolsets.iter().collect::<BTreeSet<_>>().len() == self.toolsets.len()
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct McpServerConfig {
    /// Local user consent only; never inferred from a remote annotation.
    pub trust_read_only_hints: bool,
    /// Malformed saved row, retained for repair without losing user configuration.
    /// Never included in Debug, diagnostics, or sent to the server.
    pub invalid_config: Option<serde_json::Value>,
    pub owner: McpOwner,
    pub enabled: bool,
    pub transport: McpTransport,
    /// W1 endpoint field. Empty for the STDIO variant; never sent in its YAML.
    pub url: String,
    /// Optional trusted, single-line short description for model service directory.
    pub description: Option<String>,
    pub enabled_tools: Vec<String>,
    /// Some (including empty) chooses all eligible discoveries minus these names.
    /// None preserves the exact allowlist in enabled_tools.
    pub denied_tools: Option<Vec<String>>,
    pub plugin_headers: Option<McpPluginHeaders>,
    /// Independent opt-in. A server declaration alone never grants resource access.
    pub allow_resources: bool,
}

impl fmt::Debug for McpServerConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Endpoint paths, argv, and other launch data are not diagnostics.
        f.debug_struct("McpServerConfig")
            .field("enabled", &self.enabled)
            .field("transport", &self.transport.name())
            .finish_non_exhaustive()
    }
}

#[derive(Clone, PartialEq, Eq)]
pub enum McpTransport {
    StreamableHttp,
    OAuthHttp(OAuthConfig),
    BearerHttp(String),
    GoogleWorkspace(GoogleBinding),
    Stdio(McpStdioConfig),
}

impl McpTransport {
    pub fn name(&self) -> &'static str {
        match self {
            Self::StreamableHttp | Self::OAuthHttp(_) | Self::BearerHttp(_) => "streamable_http",
            Self::GoogleWorkspace(_) => "google_workspace",
            Self::Stdio(_) => "stdio",
        }
    }
}

impl fmt::Debug for McpTransport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

impl Serialize for McpTransport {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.name())
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct McpStdioConfig {
    pub command: String,
    pub args: Vec<String>,
    pub cwd: Option<String>,
    pub env_vars: Vec<String>,
    pub env_literals: BTreeMap<String, String>,
    pub managed: Option<super::ManagedPluginLaunch>,
}

#[derive(Deserialize)]
#[serde(tag = "transport", rename_all = "snake_case")]
enum ServerInput {
    StreamableHttp {
        #[serde(default)]
        enabled: bool,
        url: String,
        #[serde(default)]
        description: Option<String>,
        oauth: Option<OAuthConfig>,
        bearer_ref: Option<String>,
        plugin_headers: Option<McpPluginHeaders>,
        #[serde(default)]
        owner: McpOwner,
        #[serde(default)]
        enabled_tools: Option<Vec<String>>,
        denied_tools: Option<Vec<String>>,
        #[serde(default)]
        allow_resources: bool,
        #[serde(default)]
        trust_read_only_hints: bool,
    },
    #[serde(alias = "guided_local_cli")]
    GoogleWorkspace {
        #[serde(default)]
        enabled: bool,
        description: Option<String>,
        owner: McpOwner,
        #[serde(default)]
        enabled_tools: Vec<String>,
        binding: Option<GoogleBinding>,
        // Discard retired CLI fields. No path, fingerprint or scope evidence survives loading.
        #[serde(rename = "executable")]
        _executable: Option<serde::de::IgnoredAny>,
        #[serde(rename = "sha256")]
        _sha256: Option<serde::de::IgnoredAny>,
        #[serde(rename = "auth_fingerprint")]
        _fingerprint: Option<serde::de::IgnoredAny>,
        #[serde(rename = "can_drive_write")]
        _drive: Option<serde::de::IgnoredAny>,
        #[serde(rename = "can_gmail_write")]
        _gmail: Option<serde::de::IgnoredAny>,
    },
    Stdio {
        #[serde(default)]
        owner: McpOwner,
        #[serde(default)]
        enabled: bool,
        #[serde(default)]
        description: Option<String>,
        command: String,
        #[serde(default)]
        args: Vec<String>,
        cwd: Option<String>,
        #[serde(default)]
        env_vars: Vec<String>,
        #[serde(default)]
        env_literals: BTreeMap<String, String>,
        managed_plugin_launch: Option<super::ManagedPluginLaunch>,
        #[serde(default)]
        enabled_tools: Option<Vec<String>>,
        denied_tools: Option<Vec<String>>,
        #[serde(default)]
        allow_resources: bool,
        #[serde(default)]
        trust_read_only_hints: bool,
    },
}

fn discovery_policy<E: serde::de::Error>(
    owner: &McpOwner,
    resources: bool,
    allowed: &Option<Vec<String>>,
    denied: Option<Vec<String>>,
) -> Result<Option<Vec<String>>, E> {
    if allowed.is_some() && denied.is_some() {
        return Err(E::custom("conflicting MCP tool policies"));
    }
    // Legacy resource-only input could omit an empty allowlist.
    Ok(denied.or_else(|| (owner.is_manual() && !resources && allowed.is_none()).then(Vec::new)))
}

impl<'de> Deserialize<'de> for McpServerConfig {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Ok(match ServerInput::deserialize(deserializer)? {
            ServerInput::StreamableHttp {
                enabled,
                url,
                description,
                oauth,
                bearer_ref,
                plugin_headers,
                owner,
                enabled_tools,
                denied_tools,
                allow_resources,
                trust_read_only_hints,
            } => Self {
                trust_read_only_hints,
                invalid_config: None,
                owner: owner.clone(),
                enabled,
                transport: match (oauth, bearer_ref) {
                    (Some(config), None) => McpTransport::OAuthHttp(config),
                    (None, Some(reference)) => McpTransport::BearerHttp(reference),
                    (None, None) => McpTransport::StreamableHttp,
                    _ => return Err(serde::de::Error::custom("MCP auth methods are exclusive")),
                },
                url,
                description,
                denied_tools: discovery_policy::<D::Error>(
                    &owner,
                    allow_resources,
                    &enabled_tools,
                    denied_tools,
                )?,
                enabled_tools: enabled_tools.unwrap_or_default(),
                plugin_headers,
                allow_resources,
            },
            ServerInput::GoogleWorkspace {
                owner,
                enabled,
                description,
                binding,
                enabled_tools,
                ..
            } => Self {
                owner,
                trust_read_only_hints: false,
                invalid_config: None,
                enabled: enabled && binding.as_ref().is_some_and(|b| !b.id.is_empty()),
                description,
                enabled_tools: if binding.is_some() {
                    enabled_tools
                } else {
                    vec![]
                },
                transport: McpTransport::GoogleWorkspace(binding.unwrap_or_default()),
                denied_tools: None,
                url: String::new(),
                plugin_headers: None,
                allow_resources: false,
            },
            ServerInput::Stdio {
                owner,
                enabled,
                description,
                command,
                args,
                cwd,
                env_vars,
                env_literals,
                managed_plugin_launch,
                enabled_tools,
                denied_tools,
                allow_resources,
                trust_read_only_hints,
            } => Self {
                trust_read_only_hints,
                invalid_config: None,
                owner: owner.clone(),
                enabled,
                transport: McpTransport::Stdio(McpStdioConfig {
                    command,
                    args,
                    cwd,
                    env_vars,
                    env_literals,
                    managed: managed_plugin_launch,
                }),
                url: String::new(),
                description,
                denied_tools: discovery_policy::<D::Error>(
                    &owner,
                    allow_resources,
                    &enabled_tools,
                    denied_tools,
                )?,
                enabled_tools: enabled_tools.unwrap_or_default(),
                plugin_headers: None,
                allow_resources,
            },
        })
    }
}

impl Serialize for McpServerConfig {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeMap;
        if let Some(raw) = &self.invalid_config {
            return raw.serialize(serializer);
        }
        let mut map = serializer.serialize_map(None)?;
        if self.trust_read_only_hints {
            map.serialize_entry("trust_read_only_hints", &true)?;
        }
        map.serialize_entry("enabled", &self.enabled)?;
        if self.owner != McpOwner::Manual {
            map.serialize_entry("owner", &self.owner)?;
        }
        map.serialize_entry("transport", &self.transport)?;
        match &self.transport {
            McpTransport::StreamableHttp => map.serialize_entry("url", &self.url)?,
            McpTransport::BearerHttp(reference) => {
                map.serialize_entry("url", &self.url)?;
                map.serialize_entry("bearer_ref", reference)?;
            }
            McpTransport::OAuthHttp(config) => {
                map.serialize_entry("url", &self.url)?;
                map.serialize_entry("oauth", config)?;
            }
            McpTransport::GoogleWorkspace(receipt) => {
                if !self.url.is_empty() || self.allow_resources || self.plugin_headers.is_some() {
                    return Err(serde::ser::Error::custom(
                        "invalid Google transport configuration",
                    ));
                }
                map.serialize_entry("binding", receipt)?;
            }
            McpTransport::Stdio(config) => {
                if !self.url.is_empty() {
                    return Err(serde::ser::Error::custom(
                        "invalid mixed MCP transport configuration",
                    ));
                }
                map.serialize_entry("command", &config.command)?;
                if !config.args.is_empty() {
                    map.serialize_entry("args", &config.args)?;
                }
                if let Some(cwd) = &config.cwd {
                    map.serialize_entry("cwd", cwd)?;
                }
                if !config.env_vars.is_empty() {
                    map.serialize_entry("env_vars", &config.env_vars)?;
                }
                if !config.env_literals.is_empty() {
                    map.serialize_entry("env_literals", &config.env_literals)?;
                }
                if let Some(managed) = &config.managed {
                    map.serialize_entry("managed_plugin_launch", managed)?;
                }
            }
        }
        if let Some(description) = &self.description {
            map.serialize_entry("description", description)?;
        }
        if let Some(headers) = &self.plugin_headers {
            map.serialize_entry("plugin_headers", headers)?;
        }
        if let Some(denied) = &self.denied_tools {
            if !self.enabled_tools.is_empty() {
                return Err(serde::ser::Error::custom("conflicting MCP tool policies"));
            }
            map.serialize_entry("denied_tools", denied)?;
        } else {
            map.serialize_entry("enabled_tools", &self.enabled_tools)?;
        }
        if self.allow_resources {
            map.serialize_entry("allow_resources", &self.allow_resources)?;
        }
        map.end()
    }
}

#[derive(Clone, PartialEq, Eq)]
pub(super) enum Target {
    Http {
        url: Url,
        headers: Option<McpPluginHeaders>,
        external: bool,
        catalog: bool,
    },
    OAuthHttp {
        headers: Option<McpPluginHeaders>,
        url: Url,
        binding: OAuthBinding,
        managed: bool,
        catalog: bool,
    },
    BearerHttp {
        url: Url,
        id: String,
        reference: String,
        headers: Option<McpPluginHeaders>,
        managed: bool,
        external: bool,
        catalog: bool,
    },
    GoogleWorkspace(GoogleBinding),
    Stdio(McpStdioConfig),
}

impl Target {
    pub(super) fn is_http(&self) -> bool {
        matches!(
            self,
            Self::Http { .. } | Self::OAuthHttp { .. } | Self::BearerHttp { .. }
        )
    }
}

#[derive(Clone, PartialEq, Eq)]
pub(super) struct Endpoint {
    pub id: String,
    pub description: Option<String>,
    pub target: Target,
    pub allowed: BTreeSet<String>,
    pub denied: Option<BTreeSet<String>>,
    pub allow_resources: bool,
    pub trust_read_only_hints: bool,
}

impl Endpoint {
    pub(super) fn stdio_identity(&self) -> Option<String> {
        let Target::Stdio(config) = &self.target else {
            return None;
        };
        // Serialize separators unambiguously; do not expose argv in diagnostics.
        let bytes = serde_json::to_vec(&(&self.id, &config.command, &config.args)).ok()?;
        let digest = ring::digest::digest(&ring::digest::SHA256, &bytes);
        Some(digest.as_ref().iter().map(|b| format!("{b:02x}")).collect())
    }

    pub fn discovers_tools(&self) -> bool {
        self.denied.is_some() || !self.allowed.is_empty()
    }

    pub fn includes_tool(&self, name: &str) -> bool {
        self.denied
            .as_ref()
            .map_or_else(|| self.allowed.contains(name), |d| !d.contains(name))
    }
}

fn unique_servers<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<BTreeMap<String, McpServerConfig>, D::Error> {
    struct Unique;
    impl<'de> serde::de::Visitor<'de> for Unique {
        type Value = BTreeMap<String, McpServerConfig>;

        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("an MCP server map with unique identities")
        }

        fn visit_map<A: serde::de::MapAccess<'de>>(
            self,
            mut map: A,
        ) -> Result<Self::Value, A::Error> {
            let mut result = BTreeMap::<String, McpServerConfig>::new();
            while let Some((key, raw)) = map.next_entry::<String, UniqueJson>()? {
                let raw = raw.0;
                let value = serde_json::from_value(raw.clone()).unwrap_or_else(|_| {
                    // A malformed plugin row retains its management identity.
                    // It is never active or trusted, but generic MCP editing
                    // cannot claim or remove the plugin's existing record.
                    let owner = raw
                        .get("owner")
                        .and_then(serde_json::Value::as_str)
                        .and_then(|name| McpOwner::try_from(name.to_owned()).ok())
                        .unwrap_or_default();
                    McpServerConfig {
                        trust_read_only_hints: false,
                        invalid_config: Some(raw),
                        owner,
                        enabled: false,
                        transport: McpTransport::StreamableHttp,
                        url: String::new(),
                        description: None,
                        enabled_tools: vec![],
                        denied_tools: None,
                        plugin_headers: None,
                        allow_resources: false,
                    }
                });
                if result.insert(key, value).is_some() {
                    return Err(serde::de::Error::custom("duplicate MCP server identity"));
                }
            }
            Ok(result)
        }
    }
    deserializer.deserialize_map(Unique)
}

pub(super) fn valid_name(value: &str, max: usize) -> bool {
    !value.is_empty()
        && value.len() <= max
        && value.as_bytes()[0].is_ascii_alphanumeric()
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_.-".contains(&b))
}

pub(super) fn valid_tool_name(value: &str) -> bool {
    crate::plugins::external::valid_tool(value)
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
        ("http", Some(Host::Domain("localhost")))
            if authority
                .split(':')
                .next()
                .is_some_and(|h| h.eq_ignore_ascii_case("localhost")) =>
        {
            Ok(url)
        }
        _ => Err(McpError::InvalidConfig),
    }
}

fn literal_path(raw: &str, absolute: bool) -> bool {
    let path = Path::new(raw);
    !raw.is_empty()
        && raw.len() <= 4096
        && !raw.chars().any(|ch| ch.is_control() || "*?".contains(ch))
        && path.is_absolute() == absolute
        && !path
            .components()
            .any(|p| matches!(p, Component::ParentDir | Component::CurDir))
        && if absolute {
            path.file_name().is_some()
        } else {
            path.components().all(|p| matches!(p, Component::Normal(_)))
        }
}

pub(super) fn is_shell_launcher(path: &Path) -> bool {
    path.file_name()
        .and_then(|file| file.to_str())
        .is_some_and(|name| {
            #[cfg(windows)]
            let folded = name.to_ascii_lowercase();
            #[cfg(windows)]
            let name = folded.strip_suffix(".exe").unwrap_or(&folded);
            matches!(
                name,
                "env"
                    | "sh"
                    | "bash"
                    | "zsh"
                    | "fish"
                    | "dash"
                    | "csh"
                    | "tcsh"
                    | "ksh"
                    | "cmd"
                    | "cmd.exe"
                    | "powershell"
                    | "powershell_ise"
                    | "pwsh"
                    | "osascript"
                    | "sudo"
                    | "su"
            )
        })
}

fn valid_env_name(name: &str) -> bool {
    let folded = name.to_ascii_uppercase();
    let name = folded.as_str();
    !name.is_empty()
        && name.len() <= 128
        && (name.as_bytes()[0].is_ascii_alphabetic() || name.as_bytes()[0] == b'_')
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
        && !name.starts_with("DYLD_")
        && !name.starts_with("LD_")
        && (!cfg!(windows)
            || !matches!(
                name,
                "SYSTEMROOT" | "WINDIR" | "SYSTEMDRIVE" | "LOCALAPPDATA"
            ))
        && !matches!(
            name,
            "PATH"
                | "HOME"
                | "TMPDIR"
                | "ENV"
                | "BASH_ENV"
                | "ZDOTDIR"
                | "NODE_OPTIONS"
                | "NPM_CONFIG_NODE_OPTIONS"
                | "NPM_CONFIG_SCRIPT_SHELL"
                | "PYTHONPATH"
                | "PYTHONHOME"
                | "RUBYOPT"
                | "PERL5OPT"
                | "HTTP_PROXY"
                | "HTTPS_PROXY"
                | "ALL_PROXY"
                | "NO_PROXY"
                | "USERPROFILE"
                | "APPDATA"
                | "XDG_CONFIG_HOME"
                | "XDG_CACHE_HOME"
                | "XDG_DATA_HOME"
        )
}

impl std::fmt::Debug for McpStdioConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("McpStdioConfig").finish_non_exhaustive()
    }
}

impl McpStdioConfig {
    pub(crate) fn validate(&self) -> Result<(), McpError> {
        if self.managed.is_some() {
            return Err(McpError::InvalidConfig);
        }
        self.validate_fields(true, false)
    }

    pub(crate) fn validate_external_declaration(&self) -> Result<(), McpError> {
        use super::plugin_runner::{interpreter_name, root_argument, runner, valid_runner_args};
        if self.managed.is_some()
            || self.command.contains("${")
            || self
                .args
                .iter()
                .any(|arg| arg.contains("${") && root_argument(arg).is_none())
            || self.cwd.as_ref().is_some_and(|cwd| {
                if cwd.contains("${") {
                    !matches!(root_argument(cwd), Some(("", _)))
                } else {
                    Path::new(cwd).is_absolute()
                }
            })
            || interpreter_name(Path::new(&self.command))
                .is_some_and(|name| !valid_runner_args(name, &self.args))
        {
            return Err(McpError::InvalidConfig);
        }
        self.validate_fields(runner(&self.command).is_some(), true)
    }

    fn validate_resolved(&self) -> Result<(), McpError> {
        let managed = self.managed.as_ref().ok_or(McpError::InvalidConfig)?;
        if !managed.root.is_absolute()
            || self.cwd.as_ref().is_some_and(|cwd| {
                Path::new(cwd).is_absolute() && !Path::new(cwd).starts_with(&managed.root)
            })
        {
            return Err(McpError::InvalidConfig);
        }
        self.validate_fields(false, true)
    }

    pub(crate) fn valid_environment(&self, external: bool) -> bool {
        let names = self
            .env_vars
            .iter()
            .chain(self.env_literals.keys())
            .collect::<Vec<_>>();
        names.len() <= 32
            && names
                .iter()
                .map(|name| name.to_ascii_uppercase())
                .collect::<BTreeSet<_>>()
                .len()
                == names.len()
            && names.iter().all(|name| {
                valid_env_name(name)
                    && !(external && super::plugin_runner::reserved_runner_env(name))
            })
            && self.env_literals.iter().all(|(name, value)| {
                !sensitive_literal_name(name)
                    && value.len() <= 4096
                    && !value.chars().any(char::is_control)
                    && !value.contains("${")
                    && !looks_like_secret(value)
            })
    }

    fn validate_fields(&self, allow_runner: bool, external: bool) -> Result<(), McpError> {
        if !(literal_path(&self.command, true)
            || (allow_runner && valid_command_name(&self.command)))
            || is_shell_launcher(Path::new(&self.command))
            || self.args.len() > 64
            || self.args.iter().map(String::len).sum::<usize>() > 16 * 1024
            || self
                .args
                .iter()
                .any(|arg| arg.contains('\0') || arg.len() > 4096)
            || self.cwd.as_deref().is_some_and(|cwd| {
                !literal_path(cwd, false) && !(external && literal_path(cwd, true))
            })
            || stdio_interpreter_name(Path::new(&self.command))
                .is_some_and(|name| !super::plugin_runner::valid_runner_args(name, &self.args))
            || !self.valid_environment(external)
        {
            return Err(McpError::InvalidConfig);
        }
        Ok(())
    }
}

impl McpServerConfig {
    pub(super) fn endpoint(&self, id: &str) -> Result<Endpoint, McpError> {
        if self.invalid_config.is_some()
            || !valid_name(id, 32)
            || self
                .description
                .as_deref()
                .is_some_and(|text| !super::directory::valid_service_description(text))
            || (self.enabled
                && self.enabled_tools.is_empty()
                && self.denied_tools.is_none()
                && (!self.allow_resources || self.owner != McpOwner::Manual))
            || self.denied_tools.as_ref().is_some_and(|denied| {
                !self.enabled_tools.is_empty()
                    || matches!(self.owner, McpOwner::Plugin(_))
                    || denied.iter().any(|name| !valid_tool_name(name))
                    || denied.iter().collect::<BTreeSet<_>>().len() != denied.len()
            })
            || self.enabled_tools.iter().any(|name| !valid_tool_name(name))
        {
            return Err(McpError::InvalidConfig);
        }
        let allowed = self.enabled_tools.iter().cloned().collect::<BTreeSet<_>>();
        if allowed.len() != self.enabled_tools.len() {
            return Err(McpError::InvalidConfig);
        }
        let external = matches!(self.owner, McpOwner::ExternalPlugin(_));
        if let Some(headers) = &self.plugin_headers {
            let builtin = headers.custom.is_empty() && headers.valid()
                && plugins::by_server(id).is_some_and(|builtin| {
                    matches!(builtin.settings, SettingsKind::GitHub)
                        && matches!(&self.owner, McpOwner::Plugin(plugin_id) if plugin_id == builtin.id)
                        && self.url == builtin.endpoint
                });
            let external_headers = external
                && !headers.readonly
                && headers.toolsets.is_empty()
                && headers.custom.iter().all(|(name, value)| {
                    !crate::external_plugin_package::is_auth_header(name)
                        && reqwest::header::HeaderName::from_bytes(name.as_bytes()).is_ok()
                        && reqwest::header::HeaderValue::from_str(value).is_ok()
                });
            if !(builtin || external_headers)
                || !matches!(
                    self.transport,
                    McpTransport::StreamableHttp
                        | McpTransport::BearerHttp(_)
                        | McpTransport::OAuthHttp(_)
                )
            {
                return Err(McpError::InvalidConfig);
            }
        }
        if external
            && (self.allow_resources
                || !matches!(
                    self.transport,
                    McpTransport::Stdio(_)
                        | McpTransport::StreamableHttp
                        | McpTransport::BearerHttp(_)
                        | McpTransport::OAuthHttp(_)
                ))
        {
            return Err(McpError::InvalidConfig);
        }
        let catalog = self.owner.catalog_entry(id, &self.url).is_some();
        let remote_url = || {
            let url = endpoint(&self.url)?;
            if external {
                super::oauth::strict_endpoint(&self.url).map_err(|_| McpError::InvalidConfig)?;
            }
            Ok(url)
        };
        let target = match &self.transport {
            McpTransport::StreamableHttp => Target::Http {
                url: remote_url()?,
                headers: self.plugin_headers.clone(),
                external: external,
                catalog,
            },
            McpTransport::BearerHttp(reference) => {
                let url = remote_url()?;
                if !reference.starts_with("mcp-bearer-")
                    || !valid_name(reference, 128)
                    || (url.scheme() != "https" && !cfg!(test))
                {
                    return Err(McpError::InvalidConfig);
                }
                Target::BearerHttp {
                    url,
                    id: id.into(),
                    reference: reference.clone(),
                    headers: self.plugin_headers.clone(),
                    managed: !self.owner.is_manual(),
                    external: external,
                    catalog,
                }
            }
            McpTransport::OAuthHttp(config) => {
                if external && *config != OAuthConfig::default() {
                    return Err(McpError::InvalidConfig);
                }
                let url = remote_url()?;
                let binding =
                    OAuthBinding::new(id, &url, config).map_err(|_| McpError::InvalidConfig)?;
                Target::OAuthHttp {
                    headers: self.plugin_headers.clone(),
                    url,
                    binding,
                    managed: !self.owner.is_manual(),
                    catalog,
                }
            }
            McpTransport::GoogleWorkspace(receipt) => {
                if !self.url.is_empty()
                    || self.allow_resources
                    || self.plugin_headers.is_some()
                    || !matches!(&self.owner, McpOwner::Plugin(plugin) if plugin == google::OWNER)
                    || id != google::SERVER
                    || (self.enabled && receipt.id.is_empty())
                    || self.enabled_tools.iter().any(|tool| !receipt.allows(tool))
                {
                    return Err(McpError::InvalidConfig);
                }
                Target::GoogleWorkspace(receipt.clone())
            }
            McpTransport::Stdio(config) => {
                if !self.url.is_empty() {
                    return Err(McpError::InvalidConfig);
                }
                if matches!(self.owner, McpOwner::ExternalPlugin(_)) {
                    if config.managed.is_some() {
                        config.validate_resolved()?;
                    } else if !self.enabled {
                        config.validate_external_declaration()?;
                    } else {
                        config.validate()?;
                    }
                } else {
                    config.validate()?;
                }
                Target::Stdio(config.clone())
            }
        };
        let description = self.description.clone().or_else(|| match &self.owner {
            McpOwner::Plugin(name) => plugins::by_id(name)
                .filter(|entry| entry.server == id)
                .and_then(|entry| {
                    super::directory::normalize_service_description(entry.description)
                }),
            _ => None,
        });
        Ok(Endpoint {
            id: id.into(),
            description,
            target,
            allowed,
            denied: self
                .denied_tools
                .as_ref()
                .map(|names| names.iter().cloned().collect()),
            allow_resources: self.allow_resources,
            trust_read_only_hints: self.trust_read_only_hints
                || self.owner.catalog_entry(id, &self.url).is_some()
                || matches!(self.transport, McpTransport::GoogleWorkspace(_)),
        })
    }
}

impl McpConfig {
    pub fn validate(&self) -> Result<(), McpError> {
        // Individual invalid rows are repairable and must not disable healthy peers.
        Ok(())
    }

    pub fn has_enabled_servers(&self) -> bool {
        self.servers.values().any(|server| server.enabled)
    }

    pub(super) fn endpoints(&self) -> Result<Vec<Endpoint>, McpError> {
        let mut endpoints = Vec::new();
        for (id, server) in &self.servers {
            if server.enabled
                && let Ok(endpoint) = server.endpoint(id)
            {
                endpoints.push(endpoint);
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

fn valid_command_name(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 255
        && value
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
        && value != "."
        && value != ".."
}

fn sensitive_literal_name(name: &str) -> bool {
    let upper = name.to_ascii_uppercase();
    upper == "KEY"
        || [
            "API_KEY",
            "APIKEY",
            "ACCESS_KEY",
            "ACCESSKEY",
            "PRIVATE_KEY",
            "PRIVATEKEY",
            "SECRET_KEY",
            "AUTH_KEY",
            "SIGNING_KEY",
            "ENCRYPTION_KEY",
            "MASTER_KEY",
            "CLIENT_KEY",
            "TOKEN",
            "SECRET",
            "PASSWORD",
            "PASSWD",
            "CREDENTIAL",
            "CREDENTIALS",
            "AUTHORIZATION",
        ]
        .iter()
        .any(|protected| upper.contains(protected))
}

fn looks_like_secret(value: &str) -> bool {
    let value = value.trim();
    [
        "sk-",
        "ghp_",
        "gho_",
        "github_pat_",
        "xoxb-",
        "xoxp-",
        "AIza",
        "AKIA",
    ]
    .iter()
    .any(|prefix| value.starts_with(prefix) && value.len() >= prefix.len() + 16)
        || value.starts_with("-----BEGIN ")
}

/// Preserve serde's duplicate-key rejection before retaining a malformed row.
struct UniqueJson(serde_json::Value);
impl<'de> Deserialize<'de> for UniqueJson {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct Visitor;
        impl<'de> serde::de::Visitor<'de> for Visitor {
            type Value = UniqueJson;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("JSON with unique keys")
            }
            fn visit_map<A: serde::de::MapAccess<'de>>(
                self,
                mut map: A,
            ) -> Result<Self::Value, A::Error> {
                let mut out = serde_json::Map::new();
                while let Some((key, value)) = map.next_entry::<String, UniqueJson>()? {
                    if out.insert(key, value.0).is_some() {
                        return Err(serde::de::Error::custom("duplicate JSON key"));
                    }
                }
                Ok(UniqueJson(out.into()))
            }
            fn visit_seq<A: serde::de::SeqAccess<'de>>(
                self,
                mut seq: A,
            ) -> Result<Self::Value, A::Error> {
                let mut out = Vec::new();
                while let Some(value) = seq.next_element::<UniqueJson>()? {
                    out.push(value.0);
                }
                Ok(UniqueJson(out.into()))
            }
            fn visit_bool<E: serde::de::Error>(self, v: bool) -> Result<Self::Value, E> {
                Ok(UniqueJson(v.into()))
            }
            fn visit_i64<E: serde::de::Error>(self, v: i64) -> Result<Self::Value, E> {
                Ok(UniqueJson(v.into()))
            }
            fn visit_u64<E: serde::de::Error>(self, v: u64) -> Result<Self::Value, E> {
                Ok(UniqueJson(v.into()))
            }
            fn visit_f64<E: serde::de::Error>(self, v: f64) -> Result<Self::Value, E> {
                Ok(UniqueJson(serde_json::json!(v)))
            }
            fn visit_str<E: serde::de::Error>(self, v: &str) -> Result<Self::Value, E> {
                Ok(UniqueJson(v.into()))
            }
            fn visit_string<E: serde::de::Error>(self, v: String) -> Result<Self::Value, E> {
                Ok(UniqueJson(v.into()))
            }
            fn visit_unit<E: serde::de::Error>(self) -> Result<Self::Value, E> {
                Ok(UniqueJson(serde_json::Value::Null))
            }
            fn visit_none<E: serde::de::Error>(self) -> Result<Self::Value, E> {
                self.visit_unit()
            }
        }
        d.deserialize_any(Visitor)
    }
}

fn stdio_interpreter_name(path: &Path) -> Option<&str> {
    let path = if path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("cmd") || e.eq_ignore_ascii_case("bat"))
    {
        Path::new(path.file_stem()?.to_str()?)
    } else {
        path
    };
    super::plugin_runner::interpreter_name(path)
}
