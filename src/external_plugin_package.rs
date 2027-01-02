//! Inert, bounded Agent Plugins 1.0 snapshots; never grants runtime authority.
use crate::http_client::{HttpClient as Client, HttpError};
use crate::mcp::oauth::OAuthAccess;
use reqwest::{Request, Response, StatusCode, Url};
use ring::digest::{Context, SHA1_FOR_LEGACY_USE_ONLY, SHA256};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::future::Future;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File, Metadata},
    io::Read,
    path::{Component, Path, PathBuf},
    time::Duration,
};
use unicode_normalization::UnicodeNormalization;

pub mod catalog;

const MANIFEST: &str = "https://agent-plugins.org/schemas/1.0.0/plugin.schema.json";
const MCP: &str = "https://agent-plugins.org/schemas/1.0.0/mcp.schema.json";
const FILE: usize = 64 * 1024;
const RESOURCE: usize = 256 * 1024;
const SCRIPT_RESOURCE: usize = 16 * 1024 * 1024;
const BUNDLE: usize = 64 * 1024 * 1024;
const ENTRIES: usize = 1000;
const PATH_ENTRIES: usize = 8192;

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
pub enum PackageSource {
    Local {
        path: PathBuf,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        subdirectory: Option<String>,
    },
    Github {
        repository: String,
        #[serde(default)]
        reference: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        subdirectory: Option<String>,
    },
}
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
pub enum PackageOrigin {
    Local {
        path: PathBuf,
    },
    Github {
        repository: String,
        commit: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reference: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        subdirectory: Option<String>,
    },
}
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RegistryEntry {
    pub id: String,
    pub repository: String,
    #[serde(default)]
    pub reference: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
}
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum PackageLimitKind {
    FileBytes,
    BundleBytes,
    Entries,
    ScanEntries,
    ResponseBytes,
    Skills,
}
impl PackageLimitKind {
    pub fn code(self) -> &'static str {
        match self {
            Self::FileBytes => "file_bytes",
            Self::BundleBytes => "bundle_bytes",
            Self::Entries => "entries",
            Self::ScanEntries => "scan_entries",
            Self::ResponseBytes => "response_bytes",
            Self::Skills => "skills",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::FileBytes => "Single file size in bytes",
            Self::BundleBytes => "Total package size in bytes",
            Self::Entries => "Package file count",
            Self::ScanEntries => "Scanned directory entry count",
            Self::ResponseBytes => "Remote response size in bytes",
            Self::Skills => "Package skill count",
        }
    }
}
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum IntakeError {
    InvalidSource,
    InvalidRegistry,
    InvalidPackage,
    InvalidDocument {
        field: &'static str,
        line: usize,
        column: usize,
    },
    InvalidField {
        field: &'static str,
    },
    HttpStatus {
        status: u16,
    },
    UnsafePath,
    PackageTooLarge,
    LimitExceeded {
        kind: PackageLimitKind,
        actual: u64,
        limit: u64,
    },
    NetworkDenied,
    FetchFailed,
    FetchTimeout,
    FetchConnection,
    GithubLoginRequired,
    GithubAccessDenied,
    SourceChanged,
    LocalUnavailable,
}
impl IntakeError {
    pub fn code(self) -> &'static str {
        match self {
            Self::InvalidSource => "invalid_plugin_source",
            Self::InvalidRegistry => "invalid_plugin_registry",
            Self::InvalidPackage | Self::InvalidDocument { .. } | Self::InvalidField { .. } => {
                "invalid_plugin_package"
            }
            Self::HttpStatus { .. } => "plugin_fetch_failed",
            Self::UnsafePath => "unsafe_plugin_path",
            Self::PackageTooLarge | Self::LimitExceeded { .. } => "plugin_package_too_large",
            Self::NetworkDenied => "mcp_access_denied",
            Self::FetchFailed => "plugin_fetch_failed",
            Self::FetchTimeout => "plugin_fetch_timeout",
            Self::FetchConnection => "plugin_fetch_connection",
            Self::GithubLoginRequired => "plugin_github_login_required",
            Self::GithubAccessDenied => "plugin_github_access_denied",
            Self::SourceChanged => "plugin_source_changed",
            Self::LocalUnavailable => "plugin_source_unavailable",
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DeclaredSkill {
    pub name: String,
    pub description: String,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum DeclaredAuth {
    DiscoverAtConnection,
    NotApplicable,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum DeclaredTransport {
    StreamableHttp,
    Sse,
    Stdio,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum BlockedReason {
    LocalCommand,
    Environment,
    LegacyTransport,
    InsecureEndpoint,
    CustomHeaders,
    InvalidDeclaration,
}
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DeclaredServer {
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub headers: BTreeMap<String, String>,
    #[serde(skip)]
    pub stdio: Option<crate::mcp::McpStdioConfig>,
    pub id: String,
    pub transport: DeclaredTransport,
    pub endpoint: Option<String>,
    pub auth: DeclaredAuth,
    pub blocked_reason: Option<BlockedReason>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Package {
    pub id: String,
    pub version: Option<String>,
    pub description: Option<String>,
    pub origin: PackageOrigin,
    pub digest: String,
    pub servers: Vec<DeclaredServer>,
    pub skills: Vec<DeclaredSkill>,
    pub files: BTreeMap<String, Vec<u8>>,
}

pub async fn inspect(
    source: &PackageSource,
    network_allowed: bool,
) -> Result<Package, IntakeError> {
    inspect_with_network_gate(source, || network_allowed).await
}

pub async fn inspect_with_network_gate(
    source: &PackageSource,
    network_allowed: impl Fn() -> bool + Send + Sync,
) -> Result<Package, IntakeError> {
    inspect_with_github_access(source, network_allowed, || async { None }).await
}

pub async fn inspect_with_github_access<A, F>(
    source: &PackageSource,
    network_allowed: impl Fn() -> bool + Send + Sync,
    access: A,
) -> Result<Package, IntakeError>
where
    A: Fn() -> F + Send + Sync,
    F: Future<Output = Option<OAuthAccess>> + Send,
{
    match source {
        PackageSource::Local { path, subdirectory } => {
            let path = path.clone();
            let subdirectory = subdirectory.clone();
            tokio::task::spawn_blocking(move || {
                let anchor = local_root(&path)?;
                let mut root = anchor.clone();
                if let Some(relative) = subdirectory.as_deref() {
                    if !valid_subdirectory(&relative) {
                        return Err(IntakeError::UnsafePath);
                    }
                    for part in relative.split('/') {
                        root.push(part);
                        let meta = fs::symlink_metadata(&root)
                            .map_err(|_| IntakeError::LocalUnavailable)?;
                        if !meta.is_dir() || is_link(&meta) {
                            return Err(IntakeError::UnsafePath);
                        }
                    }
                    if !crate::plugins::is_direct(&root) {
                        return Err(IntakeError::UnsafePath);
                    }
                }
                parse_package(
                    PackageOrigin::Local { path: root.clone() },
                    read_local_files_under(&root, &anchor, subdirectory.as_deref())?,
                    false,
                )
            })
            .await
            .map_err(|_| IntakeError::LocalUnavailable)?
        }
        PackageSource::Github {
            repository,
            reference,
            subdirectory,
        } => {
            if subdirectory
                .as_deref()
                .is_some_and(|path| !valid_subdirectory(path))
            {
                return Err(IntakeError::UnsafePath);
            }
            network_gate(network_allowed())?;
            let (repository, reference) = github_source(repository, reference.as_deref())?;
            tokio::time::timeout(
                Duration::from_secs(40),
                github_package(
                    repository,
                    &reference,
                    subdirectory.as_deref(),
                    &network_allowed,
                    access,
                ),
            )
            .await
            .map_err(|_| IntakeError::FetchTimeout)?
        }
    }
}
pub fn read_installed(path: &Path, origin: PackageOrigin) -> Result<Package, IntakeError> {
    let root = local_root(path)?;
    parse_package(origin, read_local_files(&root)?, true)
}
pub async fn registry(url: &str, network_allowed: bool) -> Result<Vec<RegistryEntry>, IntakeError> {
    registry_with_network_gate(url, || network_allowed).await
}
pub async fn registry_with_network_gate(
    url: &str,
    network_allowed: impl Fn() -> bool + Send + Sync,
) -> Result<Vec<RegistryEntry>, IntakeError> {
    Ok(registry_report_with_network_gate(url, network_allowed)
        .await?
        .entries)
}

pub struct RegistryReport {
    pub entries: Vec<RegistryEntry>,
    pub diagnostics: Vec<String>,
}

pub async fn registry_report_with_network_gate(
    url: &str,
    network_allowed: impl Fn() -> bool + Send + Sync,
) -> Result<RegistryReport, IntakeError> {
    network_gate(network_allowed())?;
    let url = registry_url(url)?;
    let data = fetch(&github_client()?, url, FILE, &network_allowed).await?;
    parse_registry_report(&data)
}

fn network_gate(allowed: bool) -> Result<(), IntakeError> {
    if allowed {
        Ok(())
    } else {
        Err(IntakeError::NetworkDenied)
    }
}
fn github_client() -> Result<Client, IntakeError> {
    crate::http_client_builder()
        .https_only(true)
        .catalog_redirects()
        .no_retries()
        .user_agent("Clew-Agent-Plugins")
        .timeout(Duration::from_secs(10))
        .build()
        .map_err(|_| IntakeError::FetchFailed)
}
#[cfg(test)]
fn github_client_with(builder: reqwest::ClientBuilder) -> Result<Client, IntakeError> {
    builder
        .https_only(true)
        .redirect(reqwest::redirect::Policy::none())
        .retry(reqwest::retry::never())
        .user_agent("Clew-Agent-Plugins")
        .timeout(Duration::from_secs(10))
        .build()
        .map(Client::from)
        .map_err(|_| IntakeError::FetchFailed)
}
fn fetch_error(error: impl Into<HttpError>) -> IntakeError {
    let error = error.into();
    if error.is_timeout() {
        IntakeError::FetchTimeout
    } else if error.is_connect() {
        IntakeError::FetchConnection
    } else {
        IntakeError::FetchFailed
    }
}
fn accept_fetch_status(status: reqwest::StatusCode) -> Result<(), IntakeError> {
    if status.is_success() {
        Ok(())
    } else {
        Err(IntakeError::HttpStatus {
            status: status.as_u16(),
        })
    }
}
async fn fetch(
    client: &Client,
    url: Url,
    limit: usize,
    network_allowed: &(impl Fn() -> bool + Sync),
) -> Result<Vec<u8>, IntakeError> {
    network_gate(network_allowed())?;
    if url.scheme() != "https"
        || !matches!(
            url.host_str(),
            Some("api.github.com" | "raw.githubusercontent.com")
        )
        || url.port_or_known_default() != Some(443)
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return Err(IntakeError::InvalidSource);
    }
    let response = client.send(client.get(url)).await.map_err(fetch_error)?;
    accept_fetch_status(response.status())?;
    bounded_body(response, limit).await
}

async fn bounded_body(mut response: Response, limit: usize) -> Result<Vec<u8>, IntakeError> {
    if let Some(len) = response.content_length().filter(|len| *len > limit as u64) {
        return Err(IntakeError::LimitExceeded {
            kind: PackageLimitKind::ResponseBytes,
            actual: len,
            limit: limit as u64,
        });
    }
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(fetch_error)? {
        if chunk.len() > limit - body.len() {
            // The observed count is already over budget. Do not consume the rest
            // merely to calculate the full content length.
            return Err(limit_exceeded(
                PackageLimitKind::ResponseBytes,
                body.len().saturating_add(chunk.len()),
                limit,
            ));
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}

#[derive(Debug)]
struct GithubRepository {
    owner: String,
    name: String,
}
impl GithubRepository {
    fn canonical(&self) -> String {
        format!("https://github.com/{}/{}", self.owner, self.name)
    }
    fn api(&self, parts: &[&str]) -> Url {
        fixed_url(
            "api.github.com",
            ["repos", &self.owner, &self.name]
                .into_iter()
                .chain(parts.iter().copied()),
        )
    }
    fn raw(&self, reference: &str, parts: impl IntoIterator<Item = impl AsRef<str>>) -> Url {
        let mut url = fixed_url(
            "raw.githubusercontent.com",
            [&self.owner, &self.name, reference],
        );
        url.path_segments_mut()
            .expect("fixed HTTPS URL")
            .extend(parts);
        url
    }
}
fn fixed_url<'a>(host: &str, parts: impl IntoIterator<Item = &'a str>) -> Url {
    let mut url = Url::parse(&format!("https://{host}")).expect("fixed HTTPS host");
    url.path_segments_mut()
        .expect("fixed HTTPS URL")
        .extend(parts);
    url
}
fn github_parts(owner: &str, name: &str) -> Result<GithubRepository, IntakeError> {
    let name = name.strip_suffix(".git").unwrap_or(name);
    if !ascii_name(owner, 39)
        || !ascii_name(name, 100)
        || owner.contains("..")
        || name.contains("..")
        || name.ends_with('.')
    {
        return Err(IntakeError::InvalidSource);
    }
    Ok(GithubRepository {
        owner: owner.to_ascii_lowercase(),
        name: name.to_ascii_lowercase(),
    })
}
pub fn valid_reference(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 200
        && !value.starts_with('-')
        && !value.contains("..")
        && !["ghp_", "gho_", "ghu_", "ghs_", "ghr_", "github_pat_"]
            .iter()
            .any(|prefix| value.contains(prefix))
        && value.split('/').all(|part| {
            !part.is_empty()
                && !part.starts_with('.')
                && !part.ends_with('.')
                && !part.ends_with(".lock")
                && part
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
        })
}
fn hex_len(value: &str, n: usize) -> bool {
    value.len() == n
        && value
            .bytes()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
}
pub fn valid_commit(value: &str) -> bool {
    hex_len(value, 40)
}
pub fn validate_commit(value: &str) -> bool {
    valid_commit(value)
}
pub fn valid_digest(value: &str) -> bool {
    hex_len(value, 64)
}
pub fn validate_repository(value: &str) -> bool {
    github_source(value, None).is_ok_and(|(repo, r)| r == "HEAD" && repo.canonical() == value)
}
fn url_input(raw: &str, host: &str) -> Result<Url, IntakeError> {
    if raw.len() > 2048
        || !raw.starts_with("https://")
        || raw
            .bytes()
            .any(|b| b.is_ascii_whitespace() || b.is_ascii_control() || b == b'\\')
    {
        return Err(IntakeError::InvalidSource);
    }
    let raw_host = raw
        .strip_prefix("https://")
        .and_then(|s| s.split('/').next());
    let url = Url::parse(raw).map_err(|_| IntakeError::InvalidSource)?;
    if raw_host != Some(host)
        || url.host_str() != Some(host)
        || url.query().is_some()
        || url.fragment().is_some()
        || url.as_str() != raw
    {
        return Err(IntakeError::InvalidSource);
    }
    Ok(url)
}
fn github_source(
    raw: &str,
    explicit_ref: Option<&str>,
) -> Result<(GithubRepository, String), IntakeError> {
    let url = url_input(raw, "github.com")?;
    let parts: Vec<_> = url
        .path()
        .trim_end_matches('/')
        .split('/')
        .skip(1)
        .collect();
    let [owner, name, tail @ ..] = parts.as_slice() else {
        return Err(IntakeError::InvalidSource);
    };
    let repo = github_parts(owner, name.strip_suffix(".git").unwrap_or(name))?;
    let reference = match (tail, explicit_ref) {
        ([], reference) => reference.unwrap_or("HEAD").to_owned(),
        (["tree", reference @ ..], None) if !reference.is_empty() => {
            percent_encoding::percent_decode_str(&reference.join("/"))
                .decode_utf8()
                .map_err(|_| IntakeError::InvalidSource)?
                .into_owned()
        }
        _ => return Err(IntakeError::InvalidSource),
    };
    if !valid_reference(&reference) {
        return Err(IntakeError::InvalidSource);
    }
    Ok((repo, reference))
}
fn registry_url(raw: &str) -> Result<Url, IntakeError> {
    let raw_form = raw.starts_with("https://raw.githubusercontent.com/");
    let url = url_input(
        raw,
        if raw_form {
            "raw.githubusercontent.com"
        } else {
            "github.com"
        },
    )?;
    let parts: Vec<_> = url.path().split('/').skip(1).collect();
    let (owner, name, reference, path) = match (raw_form, parts.as_slice()) {
        (true, [owner, name, reference, path @ ..])
        | (false, [owner, name, "blob", reference, path @ ..]) => (owner, name, reference, path),
        _ => return Err(IntakeError::InvalidSource),
    };
    let repo = github_parts(owner, name.strip_suffix(".git").unwrap_or(name))?;
    if !valid_reference(reference)
        || !path.last().is_some_and(|p| p.ends_with(".json"))
        || path.iter().any(|part| !portable_segment(part))
    {
        return Err(IntakeError::InvalidSource);
    }
    Ok(repo.raw(reference, path.iter().copied()))
}
#[cfg(test)]
fn parse_registry(data: &[u8]) -> Result<Vec<RegistryEntry>, IntakeError> {
    Ok(parse_registry_report(data)?.entries)
}

fn parse_registry_report(data: &[u8]) -> Result<RegistryReport, IntakeError> {
    #[derive(Deserialize)]
    struct Registry {
        version: u32,
        plugins: Vec<serde_json::Value>,
    }
    let registry: Registry = strict_json(data, IntakeError::InvalidRegistry)?;
    if registry.version != 1 || registry.plugins.len() > 64 {
        return Err(IntakeError::InvalidRegistry);
    }
    let mut ids = BTreeSet::new();
    let mut report = RegistryReport {
        entries: Vec::new(),
        diagnostics: Vec::new(),
    };
    for (index, node) in registry.plugins.into_iter().enumerate() {
        let decoded = (|| -> Result<RegistryEntry, &'static str> {
            let mut entry = serde_json::from_value::<RegistryEntry>(node)
                .map_err(|_| "invalid entry fields")?;
            if !valid_plugin_id(&entry.id) || !optional_text(&entry.description, 512) {
                return Err("invalid plugin identity or description");
            }
            let (repo, reference) = github_source(&entry.repository, entry.reference.as_deref())
                .map_err(|_| "invalid repository or reference")?;
            if !ids.insert(entry.id.clone()) {
                return Err("duplicate plugin identity");
            }
            entry.repository = repo.canonical();
            entry.reference = Some(reference);
            Ok(entry)
        })();
        match decoded {
            Ok(entry) => report.entries.push(entry),
            Err(reason) => report
                .diagnostics
                .push(format!("Entry {}: {reason}; skipped.", index + 1)),
        }
    }
    Ok(report)
}

#[derive(Deserialize)]
struct GitCommit {
    sha: String,
    commit: GitCommitData,
}
#[derive(Deserialize)]
struct GitCommitData {
    tree: GitSha,
}
#[derive(Deserialize)]
struct GitSha {
    sha: String,
}
#[derive(Clone, Deserialize)]
struct GitTree {
    sha: String,
    truncated: bool,
    tree: Vec<GitEntry>,
}
#[derive(Clone, Deserialize)]
struct GitEntry {
    path: String,
    mode: String,
    #[serde(rename = "type")]
    kind: String,
    sha: String,
    size: Option<usize>,
}

// These API URLs are all constructed from a validated repository and fixed REST
// segments. Private blobs use GitHub's raw media response on that API host.
// Readonly redirects stay HTTPS and strip credentials on cross-origin hops.
async fn github_api_request<S, R>(
    client: &Client,
    url: Url,
    access: Option<&OAuthAccess>,
    accept: &'static str,
    allowed: &(impl Fn() -> bool + Sync),
    send: &S,
) -> Result<Response, IntakeError>
where
    S: Fn(Request) -> R + Sync,
    R: Future<Output = Result<Response, IntakeError>>,
{
    network_gate(allowed())?;
    ensure_github_api(&url)?;
    let mut request = client.get(url).header(reqwest::header::ACCEPT, accept);
    if let Some(access) = access {
        request = request.header(
            reqwest::header::AUTHORIZATION,
            access.authorization_header(),
        );
    }
    send(request.build().map_err(fetch_error)?).await
}

fn ensure_github_api(url: &Url) -> Result<(), IntakeError> {
    if url.scheme() == "https"
        && url.host_str() == Some("api.github.com")
        && url.port_or_known_default() == Some(443)
        && url.username().is_empty()
        && url.password().is_none()
    {
        Ok(())
    } else {
        Err(IntakeError::InvalidSource)
    }
}

const GITHUB_JSON: &str = "application/vnd.github+json";
const GITHUB_RAW: &str = "application/vnd.github.raw+json";

fn auth_retry(status: StatusCode) -> bool {
    matches!(status, StatusCode::NOT_FOUND | StatusCode::UNAUTHORIZED)
}

fn authenticated_status(status: StatusCode) -> Result<(), IntakeError> {
    match status {
        StatusCode::UNAUTHORIZED => Err(IntakeError::GithubLoginRequired),
        StatusCode::NOT_FOUND => Err(IntakeError::GithubAccessDenied),
        _ => accept_fetch_status(status),
    }
}

async fn github_ref_response<A, F, S, R>(
    client: &Client,
    url: Url,
    accept: &'static str,
    allowed: &(impl Fn() -> bool + Sync),
    access: A,
    send: &S,
) -> Result<(Response, Option<OAuthAccess>), IntakeError>
where
    A: FnOnce() -> F,
    F: Future<Output = Option<OAuthAccess>>,
    S: Fn(Request) -> R + Sync,
    R: Future<Output = Result<Response, IntakeError>>,
{
    let mut response = github_api_request(client, url.clone(), None, accept, allowed, send).await?;
    let grant = if auth_retry(response.status()) {
        network_gate(allowed())?;
        let grant = access().await.ok_or(IntakeError::GithubLoginRequired)?;
        response = github_api_request(client, url, Some(&grant), accept, allowed, send).await?;
        authenticated_status(response.status())?;
        Some(grant)
    } else {
        accept_fetch_status(response.status())?;
        None
    };
    Ok((response, grant))
}

async fn github_commit<A, F, S, R>(
    client: &Client,
    repo: &GithubRepository,
    reference: &str,
    allowed: &(impl Fn() -> bool + Sync),
    access: A,
    send: &S,
) -> Result<(GitCommit, Option<OAuthAccess>), IntakeError>
where
    A: FnOnce() -> F,
    F: Future<Output = Option<OAuthAccess>>,
    S: Fn(Request) -> R + Sync,
    R: Future<Output = Result<Response, IntakeError>>,
{
    let url = repo.api(&["commits", reference]);
    let (response, grant) =
        github_ref_response(client, url, GITHUB_JSON, allowed, access, send).await?;
    let resolved: GitCommit = serde_json::from_slice(&bounded_body(response, RESOURCE).await?)
        .map_err(|_| IntakeError::FetchFailed)?;
    if !valid_commit(&resolved.sha)
        || !valid_commit(&resolved.commit.tree.sha)
        || (fixed_reference(reference) && !resolved.sha.eq_ignore_ascii_case(reference))
    {
        return Err(IntakeError::SourceChanged);
    }
    Ok((resolved, grant))
}

pub fn fixed_reference(reference: &str) -> bool {
    reference.len() == 40 && reference.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Only resolve the tracked ref; never download or replace package bytes.
pub async fn github_head<A, F>(
    repository: &str,
    reference: Option<&str>,
    network_allowed: impl Fn() -> bool + Send + Sync,
    access: A,
) -> Result<String, IntakeError>
where
    A: FnOnce() -> F + Send,
    F: Future<Output = Option<OAuthAccess>> + Send,
{
    network_gate(network_allowed())?;
    let (repo, reference) = github_source(repository, reference)?;
    if fixed_reference(&reference) {
        return Ok(reference.to_ascii_lowercase());
    }
    let client = github_client()?;
    let send = |request| async { client.execute(request).await.map_err(fetch_error) };
    github_head_with(&client, &repo, &reference, &network_allowed, access, &send).await
}

const GITHUB_SHA: &str = "application/vnd.github.sha";

async fn github_head_with<A, F, S, R>(
    client: &Client,
    repo: &GithubRepository,
    reference: &str,
    allowed: &(impl Fn() -> bool + Sync),
    access: A,
    send: &S,
) -> Result<String, IntakeError>
where
    A: FnOnce() -> F,
    F: Future<Output = Option<OAuthAccess>>,
    S: Fn(Request) -> R + Sync,
    R: Future<Output = Result<Response, IntakeError>>,
{
    let (response, _) = github_ref_response(
        client,
        repo.api(&["commits", reference]),
        GITHUB_SHA,
        allowed,
        access,
        send,
    )
    .await?;
    let body = bounded_body(response, 64).await?;
    let sha = std::str::from_utf8(&body)
        .map_err(|_| IntakeError::FetchFailed)?
        .trim();
    if !valid_commit(sha) {
        return Err(IntakeError::FetchFailed);
    }
    Ok(sha.to_owned())
}

async fn github_package<A, F>(
    repo: GithubRepository,
    reference: &str,
    subdirectory: Option<&str>,
    network_allowed: &(impl Fn() -> bool + Sync),
    access: A,
) -> Result<Package, IntakeError>
where
    A: FnOnce() -> F,
    F: Future<Output = Option<OAuthAccess>>,
{
    let client = github_client()?;
    let send = |request| async { client.execute(request).await.map_err(fetch_error) };
    github_package_with(
        &client,
        repo,
        reference,
        subdirectory,
        network_allowed,
        access,
        &send,
    )
    .await
}

async fn github_package_with<A, F, S, R>(
    client: &Client,
    repo: GithubRepository,
    reference: &str,
    subdirectory: Option<&str>,
    network_allowed: &(impl Fn() -> bool + Sync),
    access: A,
    send: &S,
) -> Result<Package, IntakeError>
where
    A: FnOnce() -> F,
    F: Future<Output = Option<OAuthAccess>>,
    S: Fn(Request) -> R + Sync,
    R: Future<Output = Result<Response, IntakeError>>,
{
    let (resolved, grant) =
        github_commit(client, &repo, reference, network_allowed, access, send).await?;
    let mut tree_sha = resolved.commit.tree.sha;
    if let Some(path) = subdirectory {
        for component in path.split('/') {
            let tree = github_tree(
                client,
                &repo,
                &tree_sha,
                false,
                grant.as_ref(),
                network_allowed,
                send,
            )
            .await?;
            tree_sha = tree
                .tree
                .into_iter()
                .find(|entry| {
                    entry.path == component
                        && entry.mode == "040000"
                        && entry.kind == "tree"
                        && valid_commit(&entry.sha)
                })
                .ok_or(IntakeError::UnsafePath)?
                .sha;
        }
    }
    let tree = github_tree(
        client,
        &repo,
        &tree_sha,
        true,
        grant.as_ref(),
        network_allowed,
        send,
    )
    .await?;
    let entries = selected_git_entries(tree.clone())?;
    let commit = resolved.sha;
    // Requests target immutable blobs from the resolved tree, with no checkout, scripts, or hooks.
    let download = |entry: GitEntry| {
        let (repo, commit, grant) = (&repo, &commit, &grant);
        async move {
            let size = entry.size.ok_or(IntakeError::InvalidPackage)?;
            let data = if let Some(grant) = grant {
                let response = github_api_request(
                    client,
                    repo.api(&["git", "blobs", &entry.sha]),
                    Some(grant),
                    GITHUB_RAW,
                    network_allowed,
                    send,
                )
                .await?;
                authenticated_status(response.status())?;
                bounded_body(response, size).await?
            } else {
                network_gate(network_allowed())?;
                let url = repo.raw(
                    commit,
                    subdirectory
                        .into_iter()
                        .flat_map(|path| path.split('/'))
                        .chain(entry.path.split('/')),
                );
                let response = send(client.get(url).build().map_err(fetch_error)?).await?;
                accept_fetch_status(response.status())?;
                bounded_body(response, size).await?
            };
            if data.len() != size || git_blob_digest(&data) != entry.sha {
                return Err(IntakeError::SourceChanged);
            }
            Ok((entry.path, data))
        }
    };
    use futures::{StreamExt, TryStreamExt};
    let mut files: BTreeMap<String, Vec<u8>> =
        futures::stream::iter(entries.into_iter().map(&download))
            .buffer_unordered(6)
            .try_collect()
            .await?;
    let scope = script_scope(
        files
            .get("mcp.json")
            .or_else(|| files.get(".mcp.json"))
            .map(Vec::as_slice),
    )?;
    let selected = git_script_entries(&tree, &scope, &files)?;
    let scripts: BTreeMap<String, Vec<u8>> =
        futures::stream::iter(selected.into_iter().map(download))
            .buffer_unordered(6)
            .try_collect()
            .await?;
    files.extend(scripts);
    parse_package(
        PackageOrigin::Github {
            repository: repo.canonical(),
            commit,
            reference: (reference != "HEAD").then(|| reference.to_owned()),
            subdirectory: subdirectory.map(str::to_owned),
        },
        files,
        false,
    )
}
async fn github_tree<S, R>(
    client: &Client,
    repo: &GithubRepository,
    sha: &str,
    recursive: bool,
    grant: Option<&OAuthAccess>,
    allowed: &(impl Fn() -> bool + Sync),
    send: &S,
) -> Result<GitTree, IntakeError>
where
    S: Fn(Request) -> R + Sync,
    R: Future<Output = Result<Response, IntakeError>>,
{
    let mut url = repo.api(&["git", "trees", sha]);
    if recursive {
        url.query_pairs_mut().append_pair("recursive", "1");
    }
    let response = github_api_request(client, url, grant, GITHUB_JSON, allowed, send).await?;
    if grant.is_some() {
        authenticated_status(response.status())?;
    } else {
        accept_fetch_status(response.status())?;
    }
    let tree: GitTree = serde_json::from_slice(&bounded_body(response, 2 * 1024 * 1024).await?)
        .map_err(|_| IntakeError::FetchFailed)?;
    if tree.sha != sha {
        return Err(IntakeError::SourceChanged);
    }
    if tree.truncated {
        return Err(IntakeError::PackageTooLarge);
    }
    Ok(tree)
}

fn selected_git_entries(tree: GitTree) -> Result<Vec<GitEntry>, IntakeError> {
    if tree.truncated {
        return Err(IntakeError::PackageTooLarge);
    }
    let mut names = BTreeSet::new();
    let mut total = 0;
    let mut selected = Vec::new();
    for entry in tree.tree {
        if !snapshot_metadata(&entry.path) {
            continue;
        }
        validate_relative(&entry.path)?;
        count_path(&mut names, &entry.path)?;
        if entry.mode == "040000"
            && entry.kind == "tree"
            && (entry.path == ".claude-plugin"
                || entry.path == "skills"
                || entry.path.starts_with("skills/")
                || entry.path == "scripts"
                || entry.path.starts_with("scripts/"))
        {
            continue;
        }
        if !matches!(entry.mode.as_str(), "100644" | "100755")
            || entry.kind != "blob"
            || !valid_commit(&entry.sha)
        {
            return Err(IntakeError::UnsafePath);
        }
        let size = entry.size.ok_or(IntakeError::InvalidPackage)?;
        if !retain_file(&entry.path)? {
            continue;
        }
        if entry.mode != "100644" {
            return Err(IntakeError::UnsafePath);
        }
        check_entry_count(selected.len() + 1)?;
        check_size(&entry.path, size, &mut total)?;
        selected.push(entry);
    }
    Ok(selected)
}
fn git_script_entries(
    tree: &GitTree,
    scope: &ScriptScope,
    files: &BTreeMap<String, Vec<u8>>,
) -> Result<Vec<GitEntry>, IntakeError> {
    let mut seen = BTreeSet::new();
    // Keep the metadata paths (including its directories) in the same
    // aggregate entry budget used by the local scan.
    for entry in &tree.tree {
        if snapshot_metadata(&entry.path) {
            count_path(&mut seen, &entry.path)?;
        }
    }
    let mut total = files.values().map(Vec::len).sum();
    let mut selected = Vec::new();
    for entry in &tree.tree {
        let path = &entry.path;
        if files.contains_key(path) || snapshot_metadata(path) {
            continue;
        }
        let selectable = scope.file(path);
        if !selectable && !scope.directory(path) {
            continue;
        }
        if !valid_managed_path(path) {
            return Err(IntakeError::UnsafePath);
        }
        if entry.mode == "040000" && entry.kind == "tree" {
            count_path(&mut seen, path)?;
            continue;
        }
        if !matches!(entry.mode.as_str(), "100644" | "100755")
            || entry.kind != "blob"
            || !valid_commit(&entry.sha)
        {
            return Err(IntakeError::UnsafePath);
        }
        if !selectable {
            continue;
        }
        count_path(&mut seen, path)?;
        check_entry_count(files.len() + selected.len() + 1)?;
        check_size(
            path,
            entry.size.ok_or(IntakeError::InvalidPackage)?,
            &mut total,
        )?;
        selected.push(entry.clone());
    }
    Ok(selected)
}

fn format_digest(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}
fn git_blob_digest(bytes: &[u8]) -> String {
    let mut context = Context::new(&SHA1_FOR_LEGACY_USE_ONLY);
    context.update(format!("blob {}\0", bytes.len()).as_bytes());
    context.update(bytes);
    format_digest(context.finish().as_ref())
}

fn local_root(path: &Path) -> Result<PathBuf, IntakeError> {
    if !path.is_absolute()
        || path
            .components()
            .any(|p| matches!(p, Component::ParentDir | Component::CurDir))
    {
        return Err(IntakeError::InvalidSource);
    }
    let meta = fs::symlink_metadata(path).map_err(|_| IntakeError::LocalUnavailable)?;
    if !meta.is_dir() || is_link(&meta) {
        return Err(IntakeError::UnsafePath);
    }
    #[cfg(windows)]
    let root = dunce::canonicalize(path);
    #[cfg(not(windows))]
    let root = fs::canonicalize(path);
    root.map_err(|_| IntakeError::LocalUnavailable)
}
fn is_link(meta: &Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        meta.file_type().is_symlink() || meta.file_attributes() & 0x400 != 0
    }
    #[cfg(not(windows))]
    meta.file_type().is_symlink()
}
fn relevant(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    lower == ".claude-plugin"
        || lower == ".claude-plugin/plugin.json"
        || lower == ".mcp.json"
        || lower == "plugin.json"
        || lower == "mcp.json"
        || lower == "skills"
        || lower.starts_with("skills/")
}
fn script_file(path: &str) -> bool {
    [".js", ".mjs", ".cjs", ".py"]
        .iter()
        .any(|ext| path.ends_with(ext))
}
pub(crate) fn valid_managed_path(path: &str) -> bool {
    !path.contains("${")
        && path.len() <= 512
        && path.split('/').count() <= 10
        && path.split('/').all(portable_segment)
}
fn portable_segment(part: &str) -> bool {
    if part.is_empty()
        || part.len() > 120
        || part.starts_with('.')
        || part.ends_with(['.', ' '])
        || part
            .chars()
            .any(|c| c.is_control() || "<>:\"/\\|?*%".contains(c))
    {
        return false;
    }
    let stem = part
        .split('.')
        .next()
        .unwrap_or("")
        .trim_end()
        .to_ascii_uppercase();
    !matches!(
        stem.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) && !["COM", "LPT"].iter().any(|prefix| {
        stem.strip_prefix(prefix).is_some_and(|suffix| {
            matches!(
                suffix,
                "0" | "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
            )
        })
    })
}
pub fn valid_subdirectory(path: &str) -> bool {
    path.len() <= 512 && path.split('/').count() <= 10 && path.split('/').all(portable_segment)
}
fn validate_relative(path: &str) -> Result<(), IntakeError> {
    if matches!(
        path,
        ".claude-plugin" | ".claude-plugin/plugin.json" | ".mcp.json"
    ) {
        return Ok(());
    }
    let parts: Vec<_> = path.split('/').collect();
    if path.len() > 512
        || parts.len() > 10
        || parts.iter().any(|part| !portable_segment(part))
        || (!matches!(
            parts.first().copied(),
            Some("plugin.json" | "mcp.json" | "skills" | "scripts")
        ) && !script_file(path))
    {
        Err(IntakeError::UnsafePath)
    } else {
        Ok(())
    }
}
fn limit_exceeded(kind: PackageLimitKind, actual: usize, limit: usize) -> IntakeError {
    IntakeError::LimitExceeded {
        kind,
        actual: actual as u64,
        limit: limit as u64,
    }
}

fn count_path(seen: &mut BTreeSet<String>, path: &str) -> Result<(), IntakeError> {
    let key: String = path.nfc().flat_map(char::to_lowercase).collect();
    if !seen.insert(key) {
        return Err(IntakeError::UnsafePath);
    }
    // Preserve a separate topology budget for directories and rejected nodes.
    // Only selected ordinary files consume the user-visible file-entry limit.
    if seen.len() > PATH_ENTRIES {
        return Err(limit_exceeded(
            PackageLimitKind::ScanEntries,
            seen.len(),
            PATH_ENTRIES,
        ));
    }
    Ok(())
}

fn check_entry_count(count: usize) -> Result<(), IntakeError> {
    if count > ENTRIES {
        return Err(limit_exceeded(PackageLimitKind::Entries, count, ENTRIES));
    }
    Ok(())
}
fn retain_file(path: &str) -> Result<bool, IntakeError> {
    match path {
        "plugin.json" | "mcp.json" | ".claude-plugin/plugin.json" | ".mcp.json" => Ok(true),
        "skills" => Err(IntakeError::InvalidPackage),
        _ if path.starts_with("skills/") => {
            let pieces: Vec<_> = path.split('/').collect();
            if pieces.len() < 3 {
                return Ok(false);
            }
            // Programs, launch scripts, agent metadata and binary resources are never installed.
            Ok(pieces[2] == "SKILL.md" && pieces.len() == 3
                || matches!(pieces[2], "references" | "assets")
                    && pieces.len() >= 4
                    && [".md", ".txt", ".json", ".csv", ".yaml", ".yml"]
                        .iter()
                        .any(|extension| path.ends_with(extension)))
        }
        _ => Err(IntakeError::InvalidPackage),
    }
}
fn check_size(path: &str, size: usize, total: &mut usize) -> Result<(), IntakeError> {
    let limit = if matches!(
        path,
        "plugin.json" | "mcp.json" | ".claude-plugin/plugin.json" | ".mcp.json"
    ) || path.ends_with("/SKILL.md")
    {
        FILE
    } else if !snapshot_metadata(path) {
        SCRIPT_RESOURCE
    } else {
        RESOURCE
    };
    if size > limit {
        return Err(limit_exceeded(PackageLimitKind::FileBytes, size, limit));
    }
    let next = total.saturating_add(size);
    if next > BUNDLE {
        return Err(limit_exceeded(PackageLimitKind::BundleBytes, next, BUNDLE));
    }
    *total = next;
    Ok(())
}
fn read_local_files(root: &Path) -> Result<BTreeMap<String, Vec<u8>>, IntakeError> {
    read_local_files_under(root, root, None)
}

fn read_local_files_under(
    root: &Path,
    anchor: &Path,
    subdirectory: Option<&str>,
) -> Result<BTreeMap<String, Vec<u8>>, IntakeError> {
    // For catalog entries use the accepted marketplace directory as the open
    // anchor, not merely a prior canonicalization of the selected child path.
    let open = |relative: &str| match subdirectory {
        Some(prefix) => open_local(anchor, &format!("{prefix}/{relative}")),
        None => open_local(anchor, relative),
    };

    let mut found = BTreeMap::new();
    let mut seen = BTreeSet::new();
    let mut total = 0;
    let mut scanned = 0;
    let mut folders = vec![String::new()];
    while let Some(folder) = folders.pop() {
        let path = root.join(&folder);
        if !crate::plugins::is_direct(&path) {
            return Err(IntakeError::UnsafePath);
        }
        for item in fs::read_dir(&path).map_err(|_| IntakeError::LocalUnavailable)? {
            scanned += 1;
            if scanned > 4096 {
                return Err(limit_exceeded(PackageLimitKind::ScanEntries, scanned, 4096));
            }
            let item = item.map_err(|_| IntakeError::LocalUnavailable)?;
            let name = item
                .file_name()
                .into_string()
                .map_err(|_| IntakeError::UnsafePath)?;
            let relative = if folder.is_empty() {
                name
            } else {
                format!("{folder}/{name}")
            };
            if !snapshot_metadata(&relative) {
                continue;
            }
            validate_relative(&relative)?;
            count_path(&mut seen, &relative)?;
            let meta =
                fs::symlink_metadata(item.path()).map_err(|_| IntakeError::LocalUnavailable)?;
            if is_link(&meta) {
                return Err(IntakeError::UnsafePath);
            }
            if meta.is_dir() {
                if matches!(
                    relative.as_str(),
                    "plugin.json" | "mcp.json" | ".claude-plugin/plugin.json" | ".mcp.json"
                ) {
                    return Err(IntakeError::InvalidPackage);
                }
                folders.push(relative);
                continue;
            }
            if !meta.is_file() {
                return Err(IntakeError::UnsafePath);
            }
            if !retain_file(&relative)? {
                continue;
            }
            let file = open(&relative)?;
            let actual = file.metadata().map_err(|_| IntakeError::LocalUnavailable)?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::MetadataExt;
                if actual.nlink() != 1 || actual.dev() != meta.dev() || actual.ino() != meta.ino() {
                    return Err(IntakeError::UnsafePath);
                }
            }
            if !actual.is_file() || is_link(&actual) || actual.len() != meta.len() {
                return Err(IntakeError::SourceChanged);
            }
            check_entry_count(found.len() + 1)?;
            let len = usize::try_from(actual.len()).map_err(|_| IntakeError::PackageTooLarge)?;
            check_size(&relative, len, &mut total)?;
            let mut bytes = Vec::new();
            file.take(actual.len() + 1)
                .read_to_end(&mut bytes)
                .map_err(|_| IntakeError::LocalUnavailable)?;
            if bytes.len() != len {
                return Err(IntakeError::SourceChanged);
            }
            found.insert(relative, bytes);
        }
    }
    let scope = script_scope(
        found
            .get("mcp.json")
            .or_else(|| found.get(".mcp.json"))
            .map(Vec::as_slice),
    )?;
    let mut dirs = if scope.roots.is_empty() {
        Vec::new()
    } else {
        vec![String::new()]
    };
    while let Some(folder) = dirs.pop() {
        let dir = root.join(&folder);
        if !crate::plugins::is_direct(&dir) {
            return Err(IntakeError::UnsafePath);
        }
        for item in fs::read_dir(dir).map_err(|_| IntakeError::LocalUnavailable)? {
            scanned += 1;
            if scanned > 8192 {
                return Err(limit_exceeded(PackageLimitKind::ScanEntries, scanned, 8192));
            }
            let item = item.map_err(|_| IntakeError::LocalUnavailable)?;
            let name = item
                .file_name()
                .into_string()
                .map_err(|_| IntakeError::UnsafePath)?;
            let relative = if folder.is_empty() {
                name
            } else {
                format!("{folder}/{name}")
            };
            if snapshot_metadata(&relative) {
                continue;
            }
            let selectable = scope.file(&relative);
            let descend = scope.directory(&relative);
            if !selectable && !descend {
                continue;
            }
            let meta =
                fs::symlink_metadata(item.path()).map_err(|_| IntakeError::LocalUnavailable)?;
            if is_link(&meta) || !valid_managed_path(&relative) {
                return Err(IntakeError::UnsafePath);
            }
            if meta.is_dir() && descend {
                count_path(&mut seen, &relative)?;
                dirs.push(relative);
                continue;
            }
            if !selectable {
                continue;
            }
            count_path(&mut seen, &relative)?;
            let file = open(&relative)?;
            let actual = file.metadata().map_err(|_| IntakeError::LocalUnavailable)?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::MetadataExt;
                if actual.nlink() != 1 || actual.dev() != meta.dev() || actual.ino() != meta.ino() {
                    return Err(IntakeError::UnsafePath);
                }
            }
            if !actual.is_file() || is_link(&actual) || actual.len() != meta.len() {
                return Err(IntakeError::SourceChanged);
            }
            check_entry_count(found.len() + 1)?;
            let size = usize::try_from(actual.len()).map_err(|_| IntakeError::PackageTooLarge)?;
            check_size(&relative, size, &mut total)?;
            let mut bytes = Vec::new();
            file.take(actual.len() + 1)
                .read_to_end(&mut bytes)
                .map_err(|_| IntakeError::LocalUnavailable)?;
            if bytes.len() != size {
                return Err(IntakeError::SourceChanged);
            }
            found.insert(relative, bytes);
        }
    }
    Ok(found)
}
#[cfg(unix)]
fn open_local(root: &Path, relative: &str) -> Result<File, IntakeError> {
    use std::{
        ffi::CString,
        os::fd::{AsRawFd, FromRawFd},
        os::unix::fs::OpenOptionsExt,
    };
    const NOFOLLOW: i32 = libc::O_NOFOLLOW | libc::O_CLOEXEC | libc::O_NONBLOCK;
    let mut current = fs::OpenOptions::new()
        .read(true)
        .custom_flags(NOFOLLOW | libc::O_DIRECTORY)
        .open(root)
        .map_err(|_| IntakeError::UnsafePath)?;
    let mut parts = relative.split('/').peekable();
    while let Some(part) = parts.next() {
        let name = CString::new(part).map_err(|_| IntakeError::UnsafePath)?;
        let flags = libc::O_RDONLY
            | NOFOLLOW
            | if parts.peek().is_some() {
                libc::O_DIRECTORY
            } else {
                0
            };
        // Open each name relative to the already opened directory, without following aliases.
        let fd = unsafe { libc::openat(current.as_raw_fd(), name.as_ptr(), flags) };
        if fd < 0 {
            return Err(IntakeError::UnsafePath);
        }
        // This successful openat descriptor is not owned elsewhere.
        current = unsafe { File::from_raw_fd(fd) };
    }
    Ok(current)
}
#[cfg(not(unix))]
fn open_local(root: &Path, relative: &str) -> Result<File, IntakeError> {
    let path = root.join(relative);
    if !crate::plugins::is_direct(&path) {
        return Err(IntakeError::UnsafePath);
    }
    let mut open = fs::OpenOptions::new();
    open.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        open.custom_flags(0x0020_0000); // FILE_FLAG_OPEN_REPARSE_POINT
    }
    let file = open.open(&path).map_err(|_| IntakeError::UnsafePath)?;
    #[cfg(windows)]
    verify_windows_handle(&file, &path)?;
    if !crate::plugins::is_direct(&path) {
        return Err(IntakeError::UnsafePath);
    }
    Ok(file)
}
#[cfg(windows)]
fn verify_windows_handle(file: &File, expected: &Path) -> Result<(), IntakeError> {
    use std::os::windows::{ffi::OsStringExt, io::AsRawHandle};
    use windows_sys::Win32::Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, GetFileInformationByHandle, GetFinalPathNameByHandleW,
    };
    let handle = file.as_raw_handle();
    let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
    if unsafe { GetFileInformationByHandle(handle, &mut info) } == 0
        || info.nNumberOfLinks != 1
        || info.dwFileAttributes & 0x400 != 0
    {
        return Err(IntakeError::UnsafePath);
    }
    let mut buffer = vec![0u16; 32768];
    let used =
        unsafe { GetFinalPathNameByHandleW(handle, buffer.as_mut_ptr(), buffer.len() as u32, 0) }
            as usize;
    if used == 0 || used >= buffer.len() {
        return Err(IntakeError::UnsafePath);
    }
    let path = PathBuf::from(std::ffi::OsString::from_wide(&buffer[..used]));
    let expected = dunce::canonicalize(expected).map_err(|_| IntakeError::UnsafePath)?;
    if !crate::plugins::same_skill_path(&path, &expected) {
        return Err(IntakeError::UnsafePath);
    }
    Ok(())
}

fn ascii_name(value: &str, max: usize) -> bool {
    !value.is_empty()
        && value.len() <= max
        && value.as_bytes()[0].is_ascii_alphanumeric()
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_.-".contains(&b))
}
pub fn valid_plugin_id(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 64
        && portable_segment(value)
        && !value.contains("--")
        && !value.contains("..")
        && value.as_bytes()[0].is_ascii_alphanumeric()
        && value.as_bytes()[value.len() - 1].is_ascii_alphanumeric()
        && value
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b".-".contains(&b))
}
pub fn valid_server_id(value: &str) -> bool {
    ascii_name(value, 32)
}
pub fn valid_tool(value: &str) -> bool {
    crate::plugins::external::valid_tool(value)
}

fn optional_text(value: &Option<String>, limit: usize) -> bool {
    value.as_ref().is_none_or(|v| {
        !v.trim().is_empty() && v.chars().count() <= limit && !v.chars().any(char::is_control)
    })
}
fn present_value<'de, D, T>(decoder: D) -> Result<Option<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::<T>::deserialize(decoder)
}
#[derive(Deserialize)]
struct Manifest {
    #[serde(rename = "$schema", default)]
    _schema: Option<String>,
    name: String,
    #[serde(default, deserialize_with = "present_value")]
    version: Option<String>,
    #[serde(default, deserialize_with = "present_value")]
    description: Option<String>,
    #[serde(rename = "author", default, deserialize_with = "present_value")]
    _author: Option<Author>,
    #[serde(rename = "homepage", default, deserialize_with = "present_value")]
    _homepage: Option<String>,
    #[serde(rename = "repository", default, deserialize_with = "present_value")]
    _repository: Option<String>,
    #[serde(rename = "license", default, deserialize_with = "present_value")]
    _license: Option<String>,
    #[serde(rename = "keywords", default, deserialize_with = "present_value")]
    _keywords: Option<Vec<String>>,
    #[serde(rename = "extensions", default, deserialize_with = "present_value")]
    _extensions: Option<BTreeMap<String, serde_json::Map<String, serde_json::Value>>>,
}
#[derive(Deserialize)]
struct Author {
    #[serde(rename = "name", default, deserialize_with = "present_value")]
    _name: Option<String>,
    #[serde(rename = "email", default, deserialize_with = "present_value")]
    _email: Option<String>,
    #[serde(rename = "url", default, deserialize_with = "present_value")]
    _url: Option<String>,
}
#[derive(Deserialize)]
struct Mcp {
    #[serde(rename = "$schema", default)]
    _schema: Option<String>,
    #[serde(rename = "mcpServers")]
    #[serde(default, deserialize_with = "nullable_default")]
    servers: BTreeMap<String, serde_json::Value>,
}
#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "kebab-case")]
enum Server {
    Stdio {
        command: String,
        #[serde(default, deserialize_with = "nullable_default")]
        args: Vec<String>,
        #[serde(default, deserialize_with = "nullable_default")]
        env: BTreeMap<String, String>,
        #[serde(default, deserialize_with = "present_value")]
        cwd: Option<String>,
    },
    #[serde(alias = "http")]
    StreamableHttp {
        url: String,
        #[serde(default, deserialize_with = "nullable_default")]
        headers: BTreeMap<String, String>,
    },
    Sse {
        url: String,
        #[serde(default, deserialize_with = "nullable_default")]
        headers: BTreeMap<String, String>,
    },
}

fn nullable_default<'de, D, T>(decoder: D) -> Result<T, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de> + Default,
{
    Ok(Option::<T>::deserialize(decoder)?.unwrap_or_default())
}

fn decode_server(id: String, mut value: serde_json::Value) -> Result<DeclaredServer, IntakeError> {
    if value.get("type").is_none() {
        if value.get("command").is_some() {
            value["type"] = serde_json::json!("stdio");
        } else if value.get("url").is_some() {
            value["type"] = serde_json::json!("streamable-http");
        }
    }
    if !valid_server_id(&id) {
        return Err(IntakeError::InvalidPackage);
    }
    let parsed = serde_json::from_value::<Server>(value)
        .map_err(|_| IntakeError::InvalidPackage)
        .and_then(|server| declared_server(id.clone(), server));
    if parsed == Err(IntakeError::UnsafePath) {
        return Err(IntakeError::UnsafePath);
    }
    Ok(parsed.unwrap_or_else(|_| DeclaredServer {
        id,
        transport: DeclaredTransport::Stdio,
        endpoint: None,
        stdio: None,
        headers: BTreeMap::new(),
        auth: DeclaredAuth::NotApplicable,
        blocked_reason: Some(BlockedReason::InvalidDeclaration),
    }))
}

fn declared_server(id: String, server: Server) -> Result<DeclaredServer, IntakeError> {
    if !valid_server_id(&id) {
        return Err(IntakeError::InvalidPackage);
    }
    let mut stdio = None;
    let (transport, endpoint, blocked_reason, headers) = match server {
        Server::Stdio {
            command,
            args,
            env,
            cwd,
        } => {
            let diagnostic = if command == "clew-blocked-invalid-declaration" {
                BlockedReason::InvalidDeclaration
            } else if command == "clew-blocked-external-environment"
                || !stdio_environment(&env).valid_environment(true)
            {
                BlockedReason::Environment
            } else {
                BlockedReason::LocalCommand
            };
            stdio = declared_stdio(command, args, env, cwd)?;
            (
                DeclaredTransport::Stdio,
                None,
                stdio.is_none().then_some(diagnostic),
                BTreeMap::new(),
            )
        }
        Server::StreamableHttp { url, headers } => {
            declared_http(DeclaredTransport::StreamableHttp, url, headers)?
        }
        Server::Sse { url, headers } => declared_http(DeclaredTransport::Sse, url, headers)?,
    };
    Ok(DeclaredServer {
        headers,
        id,
        transport,
        endpoint,
        blocked_reason,
        stdio,
        auth: if blocked_reason.is_some() || transport == DeclaredTransport::Stdio {
            DeclaredAuth::NotApplicable
        } else {
            DeclaredAuth::DiscoverAtConnection
        },
    })
}
fn snapshot_metadata(path: &str) -> bool {
    relevant(path) && !script_file(path) && !excluded_resource(path)
}

#[derive(Default)]
struct ScriptScope {
    roots: BTreeSet<String>,
    required: BTreeSet<String>,
}

fn within(path: &str, root: &str) -> bool {
    if root.is_empty() {
        return true;
    }
    let key = |input: &str| input.nfc().flat_map(char::to_lowercase).collect::<String>();
    let path = key(path);
    let root = key(root);
    path == root
        || path
            .strip_prefix(&root)
            .is_some_and(|tail| tail.starts_with('/'))
}

fn excluded_resource(path: &str) -> bool {
    if matches!(
        path,
        ".claude-plugin" | ".claude-plugin/plugin.json" | ".mcp.json"
    ) {
        return false;
    }
    // Preserve the fail-closed traversal diagnostic instead of treating dot
    // components as ordinary hidden assets to silently skip.
    if path.split('/').any(|part| matches!(part, "." | "..")) {
        return false;
    }
    path.split('/').any(|part| {
        part.starts_with('.')
            || matches!(
                part.to_ascii_lowercase().as_str(),
                "node_modules" | "__pycache__" | "coverage" | "target" | "vendor"
            )
    })
}

fn script_resource(path: &str) -> bool {
    path.rsplit_once('.').is_some_and(|(_, ext)| {
        matches!(
            ext,
            "js" | "mjs"
                | "cjs"
                | "py"
                | "json"
                | "toml"
                | "lock"
                | "txt"
                | "md"
                | "yml"
                | "yaml"
                | "ini"
                | "cfg"
                | "csv"
                | "sql"
                | "html"
                | "css"
                | "wasm"
        )
    })
}

impl ScriptScope {
    fn add(&mut self, path: &str) -> Result<(), IntakeError> {
        if excluded_resource(path) {
            return Err(IntakeError::UnsafePath);
        }
        if script_resource(path) {
            self.required.insert(path.to_owned());
            self.roots
                .insert(path.split_once('/').map_or("", |(dir, _)| dir).to_owned());
        } else {
            self.roots.insert(path.to_owned());
        }
        Ok(())
    }

    fn file(&self, path: &str) -> bool {
        let (parent, leaf) = path.rsplit_once('/').unwrap_or(("", path));
        !excluded_resource(path)
            && (self.required.contains(path)
                || script_resource(path)
                    && self.roots.iter().any(|root| {
                        within(path, root)
                            || within(root, parent)
                                && matches!(
                                    leaf.to_ascii_lowercase().as_str(),
                                    "package.json"
                                        | "tsconfig.json"
                                        | "pyproject.toml"
                                        | "uv.toml"
                                        | "uv.lock"
                                        | "requirements.txt"
                                        | "package-lock.json"
                                )
                    }))
    }

    fn directory(&self, path: &str) -> bool {
        !excluded_resource(path)
            && self
                .roots
                .iter()
                .any(|root| within(path, root) || within(root, path))
    }
}

fn stdio_scope<'a>(
    configs: impl Iterator<Item = &'a crate::mcp::McpStdioConfig>,
) -> Result<ScriptScope, IntakeError> {
    let mut scope = ScriptScope::default();
    for config in configs {
        for (_, path) in config
            .args
            .iter()
            .chain(config.cwd.iter())
            .filter_map(|arg| crate::mcp::plugin_runner::root_argument(arg))
        {
            scope.add(path)?;
        }
    }
    Ok(scope)
}

fn script_scope(mcp: Option<&[u8]>) -> Result<ScriptScope, IntakeError> {
    let Some(data) = mcp else {
        return Ok(ScriptScope::default());
    };
    let mcp: Mcp = strict_document(data, "mcp.json")?;
    let servers = mcp
        .servers
        .into_iter()
        .map(|(id, server)| decode_server(id, server))
        .collect::<Result<Vec<_>, _>>()?;
    stdio_scope(servers.iter().filter_map(|server| server.stdio.as_ref()))
}

fn stdio_environment(env: &BTreeMap<String, String>) -> crate::mcp::McpStdioConfig {
    let (mut env_vars, mut env_literals) = (Vec::new(), BTreeMap::new());
    for (name, value) in env {
        if value == &format!("${{{name}}}") {
            env_vars.push(name.clone());
        } else {
            env_literals.insert(name.clone(), value.clone());
        }
    }
    crate::mcp::McpStdioConfig {
        command: String::new(),
        args: Vec::new(),
        cwd: None,
        managed: None,
        env_vars,
        env_literals,
    }
}

fn declared_stdio(
    command: String,
    args: Vec<String>,
    env: BTreeMap<String, String>,
    cwd: Option<String>,
) -> Result<Option<crate::mcp::McpStdioConfig>, IntakeError> {
    if let Some(relative) = command.strip_prefix("./") {
        validate_stdio_path(relative)?;
    }
    use crate::mcp::plugin_runner::root_argument;
    if args.iter().chain(cwd.iter()).any(|arg| {
        arg.contains("${CLEW_PLUGIN_ROOT}") || arg.contains("${CLAUDE_PLUGIN_ROOT}")
    } && root_argument(arg).is_none()) {
        return Err(IntakeError::UnsafePath);
    }
    let cwd = match cwd.as_deref() {
        Some("." | "./") => None,
        Some(dir) => Some(dir.strip_prefix("./").unwrap_or(dir).to_owned()),
        None => None,
    };
    let config = crate::mcp::McpStdioConfig {
        command,
        args,
        cwd,
        ..stdio_environment(&env)
    };
    Ok(config
        .validate_external_declaration()
        .is_ok()
        .then_some(config))
}
fn validate_stdio_path(relative: &str) -> Result<(), IntakeError> {
    if relative.len() > 512 || relative.split('/').any(|x| !portable_segment(x)) {
        return Err(IntakeError::UnsafePath);
    }
    Ok(())
}
/// Credential/connection control headers cannot be supplied by package metadata.
/// Pagination and idempotency headers are ordinary data, not credentials.
pub fn is_auth_header(name: &str) -> bool {
    matches!(
        name.to_ascii_lowercase().as_str(),
        "authorization"
            | "proxy-authorization"
            | "cookie"
            | "set-cookie"
            | "x-api-key"
            | "api-key"
            | "apikey"
            | "x-auth-token"
            | "x-access-token"
            | "x-api-token"
            | "x-auth-key"
            | "host"
            | "connection"
            | "content-length"
            | "transfer-encoding"
            | "mcp-session-id"
            | "mcp-protocol-version"
            | "accept"
            | "content-type"
    )
}

fn declared_http(
    transport: DeclaredTransport,
    raw: String,
    headers: BTreeMap<String, String>,
) -> Result<
    (
        DeclaredTransport,
        Option<String>,
        Option<BlockedReason>,
        BTreeMap<String, String>,
    ),
    IntakeError,
> {
    if raw.len() > 2048
        || raw
            .bytes()
            .any(|b| b.is_ascii_control() || b.is_ascii_whitespace() || b == b'\\')
    {
        return Err(IntakeError::InvalidPackage);
    }
    let (scheme, remainder) = raw.split_once("://").ok_or(IntakeError::InvalidPackage)?;
    let authority = remainder.split('/').next().unwrap_or("");
    let url = Url::parse(&raw).map_err(|_| IntakeError::InvalidPackage)?;
    if authority.contains('@')
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
        || url.port() == Some(0)
        || url.host().is_none()
        || !matches!(scheme, "https" | "http")
    {
        return Err(IntakeError::InvalidPackage);
    }
    let mut names = BTreeSet::new();
    for (key, value) in &headers {
        let key_lower = key.to_ascii_lowercase();
        if !names.insert(key_lower.clone())
            || http::HeaderName::from_bytes(key.as_bytes()).is_err()
            || http::HeaderValue::from_str(value).is_err()
        {
            return Err(IntakeError::InvalidPackage);
        }
    }
    let blocked = if transport == DeclaredTransport::Sse {
        Some(BlockedReason::LegacyTransport)
    } else if scheme != "https" {
        Some(BlockedReason::InsecureEndpoint)
    } else if headers
        .keys()
        .any(|name| is_auth_header(name) || name == "x-clew-unsupported-configuration")
    {
        Some(BlockedReason::CustomHeaders)
    } else {
        None
    };
    let headers = if blocked.is_some() {
        BTreeMap::new()
    } else {
        headers
    };
    Ok((transport, Some(url.to_string()), blocked, headers))
}

fn parse_package(
    origin: PackageOrigin,
    mut files: BTreeMap<String, Vec<u8>>,
    stored: bool,
) -> Result<Package, IntakeError> {
    if let Some(bytes) = files.remove(".claude-plugin/plugin.json") {
        files.entry("plugin.json".into()).or_insert(bytes);
    }
    if let Some(bytes) = files.remove(".mcp.json") {
        files.entry("mcp.json".into()).or_insert(bytes);
    }
    let manifest: Manifest = strict_document(
        files.get("plugin.json").ok_or(IntakeError::InvalidField {
            field: "plugin.json",
        })?,
        "plugin.json",
    )?;
    for (valid, field) in [
        (valid_plugin_id(&manifest.name), "plugin.json.name"),
        (optional_text(&manifest.version, 128), "plugin.json.version"),
        (
            optional_text(&manifest.description, 512),
            "plugin.json.description",
        ),
    ] {
        if !valid {
            return Err(IntakeError::InvalidField { field });
        }
    }
    let mut servers = Vec::new();
    if let Some(raw) = files.get("mcp.json") {
        let mcp: Mcp = strict_document(raw, "mcp.json")?;
        if mcp
            .servers
            .keys()
            .map(|id| id.to_ascii_lowercase())
            .collect::<BTreeSet<_>>()
            .len()
            != mcp.servers.len()
        {
            return Err(IntakeError::InvalidPackage);
        }
        servers = mcp
            .servers
            .into_iter()
            .map(|(name, server)| decode_server(name, server))
            .collect::<Result<_, _>>()?;
        let normalized = inert_mcp_file(&servers)?;
        if stored && *raw != normalized {
            return Err(IntakeError::SourceChanged);
        }
        files.insert("mcp.json".into(), normalized);
    }
    let mut skills = Vec::new();
    let mut names = BTreeSet::new();
    for (path, bytes) in &files {
        if path.starts_with("skills/") {
            let text = std::str::from_utf8(bytes).map_err(|_| IntakeError::InvalidPackage)?;
            if text.contains('\0') {
                return Err(IntakeError::InvalidPackage);
            }
            if let Some(name) = path
                .strip_prefix("skills/")
                .and_then(|p| p.strip_suffix("/SKILL.md"))
            {
                let description = parse_skill(text, name)?;
                if skills.len() >= 24 {
                    return Err(limit_exceeded(
                        PackageLimitKind::Skills,
                        skills.len() + 1,
                        24,
                    ));
                }
                if !names.insert(name.to_owned()) {
                    return Err(IntakeError::InvalidPackage);
                }
                skills.push(DeclaredSkill {
                    name: name.into(),
                    description,
                });
            }
        }
    }
    let scope = stdio_scope(servers.iter().filter_map(|server| server.stdio.as_ref()))?;
    if scope.required.iter().any(|path| !files.contains_key(path)) {
        return Err(IntakeError::InvalidPackage);
    }
    files.retain(|path, _| {
        if !snapshot_metadata(path) {
            return scope.file(path);
        }
        path.strip_prefix("skills/")
            .is_none_or(|rest| rest.split('/').next().is_some_and(|n| names.contains(n)))
    });
    // Normalizing mcp.json can change its encoded size. Preview must
    // enforce the same limits as the later installed-snapshot re-read.
    let mut normalized_total = 0;
    for (path, bytes) in &files {
        check_size(path, bytes.len(), &mut normalized_total)?;
    }
    let digest = bundle_digest(&files);
    Ok(Package {
        id: manifest.name,
        version: manifest.version,
        description: manifest.description,
        origin,
        digest,
        servers,
        skills,
        files,
    })
}

/// Preserve validated commands and environment references only. Strip blocked
/// commands and custom headers, which may contain credentials.
fn inert_mcp_file(servers: &[DeclaredServer]) -> Result<Vec<u8>, IntakeError> {
    use serde_json::{Map, Value, json};
    let entries: Map<String, Value> = servers
        .iter()
        .map(|server| {
            let config = match server.transport {
                DeclaredTransport::Stdio => match &server.stdio {
                    Some(config) => {
                        let mut env = config.env_literals.clone();
                        env.extend(config.env_vars.iter().map(|name| (name.clone(), format!("${{{name}}}"))));
                        let mut value = json!({"type":"stdio", "command":config.command,
                            "args":config.args, "env":env});
                        if let Some(cwd) = &config.cwd {
                            value["cwd"] = json!(cwd);
                        }
                        value
                    }
                    None => json!({
                        "type": "stdio", "command": if server.blocked_reason == Some(BlockedReason::InvalidDeclaration) {
                            "clew-blocked-invalid-declaration"
                        } else if server.blocked_reason == Some(BlockedReason::Environment) {
                            "clew-blocked-external-environment"
                        } else { "clew-blocked-external-command" }
                    }),
                },
                transport => {
                    let mut value = json!({"type": transport, "url": server.endpoint});
                    if !server.headers.is_empty() {
                        value["headers"] = json!(server.headers);
                    }
                    if server.blocked_reason == Some(BlockedReason::CustomHeaders) {
                        value["headers"] = json!({"x-clew-unsupported-configuration":"blocked"});
                    }
                    value
                }
            };
            (server.id.clone(), config)
        })
        .collect();
    serde_json::to_vec(&json!({"$schema": MCP, "mcpServers": entries}))
        .map_err(|_| IntakeError::InvalidPackage)
}
fn parse_skill(text: &str, directory: &str) -> Result<String, IntakeError> {
    #[derive(Deserialize)]
    struct Frontmatter {
        name: String,
        description: String,
    }
    let mut lines = text.trim_start_matches('\u{feff}').split_inclusive('\n');
    if lines.next().map(|line| line.trim_end_matches(['\r', '\n'])) != Some("---") {
        return Err(IntakeError::InvalidPackage);
    }
    let mut frontmatter = String::new();
    for line in lines {
        if line.trim_end_matches(['\r', '\n']) == "---" {
            let metadata: Frontmatter =
                serde_yaml_ng::from_str(&frontmatter).map_err(|_| IntakeError::InvalidPackage)?;
            if !valid_plugin_id(&metadata.name)
                || metadata.name.contains('.')
                || metadata.name != directory
                || !optional_text(&Some(metadata.description.clone()), 1024)
            {
                return Err(IntakeError::InvalidPackage);
            }
            return Ok(metadata.description);
        }
        frontmatter.push_str(line);
    }
    Err(IntakeError::InvalidPackage)
}
fn bundle_digest(files: &BTreeMap<String, Vec<u8>>) -> String {
    let mut context = Context::new(&SHA256);
    context.update(b"clew.agent-plugin-bundle.v1\0");
    for (name, bytes) in files {
        context.update(&(name.len() as u64).to_be_bytes());
        context.update(name.as_bytes());
        context.update(&(bytes.len() as u64).to_be_bytes());
        context.update(bytes);
    }
    format_digest(context.finish().as_ref())
}

fn strict_document<T: DeserializeOwned>(
    bytes: &[u8],
    field: &'static str,
) -> Result<T, IntakeError> {
    strict_json_diagnostic(bytes).map_err(|error| IntakeError::InvalidDocument {
        field,
        line: error.line(),
        column: error.column(),
    })
}

pub fn strict_json<T: DeserializeOwned>(
    bytes: &[u8],
    error: IntakeError,
) -> Result<T, IntakeError> {
    strict_json_diagnostic(bytes).map_err(|_| error)
}

// Typed serde rejects duplicate fixed fields, but maps normally keep the last
// entry. Validate raw nesting first so a reviewed endpoint can never be overwritten.
fn strict_json_diagnostic<T: DeserializeOwned>(bytes: &[u8]) -> Result<T, serde_json::Error> {
    struct Unique;
    struct Check;
    impl<'de> serde::de::Visitor<'de> for Check {
        type Value = Unique;
        fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
            f.write_str("JSON without duplicate object keys")
        }
        fn visit_bool<E>(self, _: bool) -> Result<Unique, E> {
            Ok(Unique)
        }
        fn visit_i64<E>(self, _: i64) -> Result<Unique, E> {
            Ok(Unique)
        }
        fn visit_u64<E>(self, _: u64) -> Result<Unique, E> {
            Ok(Unique)
        }
        fn visit_f64<E>(self, _: f64) -> Result<Unique, E> {
            Ok(Unique)
        }
        fn visit_unit<E>(self) -> Result<Unique, E> {
            Ok(Unique)
        }
        fn visit_str<E>(self, _: &str) -> Result<Unique, E> {
            Ok(Unique)
        }
        fn visit_seq<A: serde::de::SeqAccess<'de>>(self, mut seq: A) -> Result<Unique, A::Error> {
            while seq.next_element::<Unique>()?.is_some() {}
            Ok(Unique)
        }
        fn visit_map<A: serde::de::MapAccess<'de>>(self, mut map: A) -> Result<Unique, A::Error> {
            let mut keys = BTreeSet::new();
            while let Some(key) = map.next_key::<String>()? {
                if !keys.insert(key) {
                    return Err(serde::de::Error::custom("duplicate JSON property"));
                }
                map.next_value::<Unique>()?;
            }
            Ok(Unique)
        }
    }
    impl<'de> Deserialize<'de> for Unique {
        fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
            deserializer.deserialize_any(Check)
        }
    }
    serde_json::from_slice::<Unique>(bytes)?;
    serde_json::from_slice(bytes)
}

#[cfg(test)]
#[path = "external_plugin_package_tests.rs"]
mod tests;

#[cfg(test)]
mod proxy_tests {
    use super::*;
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::{TcpListener, TcpStream},
        time::timeout,
    };

    fn local_client(listener: &TcpListener) -> Client {
        // Explicit test-only route; no system or environment mutation, no cloud.
        let proxy =
            reqwest::Proxy::all(format!("http://{}", listener.local_addr().unwrap())).unwrap();
        github_client_with(reqwest::Client::builder().no_proxy().proxy(proxy)).unwrap()
    }

    async fn connect_head(stream: &mut TcpStream) -> String {
        let mut head = Vec::new();
        while !head.ends_with(b"\r\n\r\n") {
            assert!(head.len() < 8192, "fixture CONNECT headers are bounded");
            head.push(stream.read_u8().await.unwrap());
        }
        String::from_utf8(head).unwrap()
    }

    #[tokio::test]
    async fn github_package_fetch_socks5_and_socks5h_send_domain_without_local_dns() {
        for scheme in ["socks5", "socks5h"] {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let client = crate::http_client_builder()
                .proxy_for_tests(
                    format!("{scheme}://{}", listener.local_addr().unwrap())
                        .parse()
                        .unwrap(),
                )
                .https_only(true)
                .catalog_redirects()
                .no_retries()
                .build()
                .unwrap();
            let fixture = async {
                let (mut stream, _) = listener.accept().await.unwrap();
                let mut greeting = [0; 3];
                stream.read_exact(&mut greeting).await.unwrap();
                assert_eq!(greeting, [5, 1, 0]);
                stream.write_all(&[5, 0]).await.unwrap();
                let mut request = [0; 5];
                stream.read_exact(&mut request).await.unwrap();
                assert_eq!(&request[..4], &[5, 1, 0, 3]);
                let mut domain = vec![0; request[4] as usize];
                stream.read_exact(&mut domain).await.unwrap();
                assert_eq!(domain, b"api.github.com");
                assert_eq!(stream.read_u16().await.unwrap(), 443);
                stream
                    .write_all(&[5, 2, 0, 1, 0, 0, 0, 0, 0, 0])
                    .await
                    .unwrap();
            };
            let (result, ()) = timeout(Duration::from_secs(4), async {
                tokio::join!(
                    fetch(
                        &client,
                        Url::parse("https://api.github.com/fixture").unwrap(),
                        1024,
                        &|| true
                    ),
                    fixture
                )
            })
            .await
            .unwrap();
            assert_eq!(result, Err(IntakeError::FetchConnection));
        }
    }

    #[tokio::test]
    async fn selected_proxy_only_receives_the_exact_github_authorities_and_never_chases_connect_redirects()
     {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let client = local_client(&listener);
        for host in ["api.github.com", "raw.githubusercontent.com"] {
            let path = Url::parse(&format!("https://{host}/fixture-private-path")).unwrap();
            let proxy = async {
                let (mut stream, _) = listener.accept().await.unwrap();
                let head = connect_head(&mut stream).await;
                assert_eq!(
                    head.lines().next().unwrap(),
                    format!("CONNECT {host}:443 HTTP/1.1"),
                );
                assert!(!head.contains("fixture-private-path"));
                stream.write_all(b"HTTP/1.1 302 Found\r\nLocation: http://127.0.0.1:9/never-contact\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").await.unwrap();
            };
            let (result, ()) = timeout(Duration::from_secs(3), async {
                tokio::join!(fetch(&client, path, 1024, &|| true), proxy)
            })
            .await
            .unwrap();
            assert_eq!(result, Err(IntakeError::FetchConnection));
        }
        assert!(
            timeout(Duration::from_millis(100), listener.accept())
                .await
                .is_err()
        );
        // Outer TLS HTTP responses have the same fail-closed status contract,
        // independently of proxy CONNECT handshake responses above.
        assert_eq!(
            accept_fetch_status(reqwest::StatusCode::FOUND),
            Err(IntakeError::HttpStatus { status: 302 })
        );
        assert_eq!(
            accept_fetch_status(reqwest::StatusCode::TEMPORARY_REDIRECT),
            Err(IntakeError::HttpStatus { status: 307 })
        );
    }

    #[tokio::test]
    async fn project_deny_and_host_validation_precede_any_proxy_socket() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let client = local_client(&listener);
        assert_eq!(
            fetch(
                &client,
                Url::parse("https://api.github.com/fixture").unwrap(),
                64,
                &|| false
            )
            .await,
            Err(IntakeError::NetworkDenied),
        );
        for raw in [
            "https://api.github.com.example.invalid/path",
            "https://raw.githubusercontent.com.example.invalid/path",
            "https://api.github.com:444/path",
            "http://api.github.com/path",
            "https://127.0.0.1/path",
            "https://fixture@api.github.com/path",
        ] {
            assert_eq!(
                fetch(&client, Url::parse(raw).unwrap(), 64, &|| true).await,
                Err(IntakeError::InvalidSource),
            );
        }
        assert!(matches!(
            registry("https://example.invalid/untrusted-registry.json", false).await,
            Err(IntakeError::NetworkDenied),
        ));
        assert!(matches!(
            inspect(
                &PackageSource::Github {
                    repository: "https://example.invalid/elsewhere/repo".to_owned(),
                    reference: None,
                    subdirectory: None,
                },
                false
            )
            .await,
            Err(IntakeError::NetworkDenied),
        ));
        assert!(
            timeout(Duration::from_millis(100), listener.accept())
                .await
                .is_err()
        );
    }
}

#[cfg(test)]
mod bundled_script_snapshot_tests {
    use super::*;

    fn fixture() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join("scripts/lib")).unwrap();
        fs::create_dir_all(dir.path().join("scripts/node_modules/cache")).unwrap();
        fs::create_dir_all(dir.path().join("scripts/.git/refs")).unwrap();
        fs::write(
            dir.path().join("plugin.json"),
            format!(r#"{{"$schema":"{MANIFEST}","name":"fixture"}}"#),
        )
        .unwrap();
        fs::write(dir.path().join("mcp.json"), serde_json::json!({
            "$schema": MCP,
            "mcpServers": {
                "script": {"type":"stdio","command":"node","args":["${CLEW_PLUGIN_ROOT}/scripts/main.js"]}
            }
        }).to_string()).unwrap();
        fs::write(dir.path().join("package.json"), r#"{"type":"module"}"#).unwrap();
        fs::write(
            dir.path().join("scripts/main.js"),
            format!(
                "//{}\nimport './lib/helper.js';",
                "a".repeat(2 * 1024 * 1024)
            ),
        )
        .unwrap();
        fs::write(
            dir.path().join("scripts/lib/helper.js"),
            "export const fixture = 42;",
        )
        .unwrap();
        fs::write(
            dir.path().join("scripts/node_modules/cache/ignored.js"),
            "ignored",
        )
        .unwrap();
        fs::write(dir.path().join("scripts/.git/refs/ignored.js"), "ignored").unwrap();
        dir
    }

    #[test]
    fn local_script_snapshot_keeps_modules_and_package_metadata_under_size_budget() {
        let fixture = fixture();
        let root = local_root(fixture.path()).unwrap();
        for n in 0..160 {
            fs::write(root.join("scripts").join(format!("module-{n}.js")), "").unwrap();
        }
        let files = read_local_files(&root).unwrap();
        assert!(files["scripts/main.js"].len() > 1024 * 1024);
        assert!(files.contains_key("scripts/lib/helper.js"));
        assert!(files.contains_key("package.json"));
        assert_eq!(files.len(), 165);
        let package =
            parse_package(PackageOrigin::Local { path: root.clone() }, files, false).unwrap();
        assert!(package.files.contains_key("scripts/lib/helper.js"));
        assert!(package.files.contains_key("package.json"));
        fs::write(
            root.join("scripts/main.js"),
            vec![b'x'; SCRIPT_RESOURCE + 1],
        )
        .unwrap();
        assert!(matches!(
            read_local_files(&root),
            Err(IntakeError::LimitExceeded {
                kind: PackageLimitKind::FileBytes,
                actual,
                limit,
            }) if actual == SCRIPT_RESOURCE as u64 + 1 && limit == SCRIPT_RESOURCE as u64
        ));
    }

    #[test]
    fn package_limits_report_entry_and_combined_byte_thresholds() {
        assert_eq!(check_entry_count(ENTRIES), Ok(()));
        assert_eq!(
            check_entry_count(ENTRIES + 1),
            Err(limit_exceeded(
                PackageLimitKind::Entries,
                ENTRIES + 1,
                ENTRIES
            ))
        );

        let mut bytes = 0;
        for _ in 0..4 {
            check_size("scripts/module.js", SCRIPT_RESOURCE, &mut bytes).unwrap();
        }
        assert_eq!(bytes, BUNDLE);
        assert_eq!(
            check_size("scripts/additional.js", 1, &mut bytes),
            Err(limit_exceeded(
                PackageLimitKind::BundleBytes,
                BUNDLE + 1,
                BUNDLE
            ))
        );
        assert_eq!(
            check_size("mcp.json", FILE + 1, &mut 0),
            Err(limit_exceeded(PackageLimitKind::FileBytes, FILE + 1, FILE))
        );
    }

    #[test]
    fn local_snapshot_allows_one_thousand_files_plus_directories() {
        let fixture = fixture();
        let root = local_root(fixture.path()).unwrap();
        for index in 0..(ENTRIES - 5) {
            fs::write(
                root.join("scripts/lib").join(format!("file-{index}.js")),
                "",
            )
            .unwrap();
        }
        assert_eq!(read_local_files(&root).unwrap().len(), ENTRIES);
        fs::write(root.join("scripts/lib/excess.js"), "").unwrap();
        assert!(matches!(
            read_local_files(&root),
            Err(IntakeError::LimitExceeded {
                kind: PackageLimitKind::Entries,
                actual: 1001,
                limit: 1000
            })
        ));
    }

    #[cfg(unix)]
    #[test]
    fn local_script_snapshot_rejects_symlinked_dependencies() {
        let fixture = fixture();
        let root = local_root(fixture.path()).unwrap();
        std::os::unix::fs::symlink(
            root.join("scripts/lib/helper.js"),
            root.join("scripts/escaped.js"),
        )
        .unwrap();
        assert!(matches!(
            read_local_files(&root),
            Err(IntakeError::UnsafePath)
        ));
    }

    #[test]
    fn git_script_snapshot_has_same_selection_and_rejects_symlinks() {
        let fixture = fixture();
        let mcp = fs::read(fixture.path().join("mcp.json")).unwrap();
        let scope = script_scope(Some(&mcp)).unwrap();
        let mock = |path: &str, mode: &str| GitEntry {
            path: path.into(),
            mode: mode.into(),
            kind: if mode == "040000" { "tree" } else { "blob" }.into(),
            sha: "b".repeat(40),
            size: (mode != "040000").then_some(1024),
        };
        let mut tree = GitTree {
            sha: "a".repeat(40),
            truncated: false,
            tree: vec![
                mock("package.json", "100644"),
                mock("scripts", "040000"),
                mock("scripts/main.js", "100644"),
                mock("scripts/lib", "040000"),
                mock("scripts/lib/helper.js", "100644"),
                mock("scripts/.git/ignored.js", "120000"),
                mock("scripts/node_modules/ignored.js", "120000"),
                mock("scripts/not-a-resource.bin", "100644"),
            ],
        };
        let selected = git_script_entries(&tree, &scope, &BTreeMap::new()).unwrap();
        assert_eq!(
            selected
                .iter()
                .map(|entry| entry.path.as_str())
                .collect::<Vec<_>>(),
            ["package.json", "scripts/main.js", "scripts/lib/helper.js"]
        );
        tree.tree.push(mock("scripts/link.js", "120000"));
        assert!(matches!(
            git_script_entries(&tree, &scope, &BTreeMap::new()),
            Err(IntakeError::UnsafePath)
        ));
    }
}
