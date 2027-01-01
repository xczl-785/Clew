//! Host-owned egress policy. Adapted from Ariadne 24d02ba's runtime/network:
//! environment is exclusive; OS automatic routing receives the complete URL.
use futures::{
    FutureExt,
    future::{BoxFuture, Shared},
};
use reqwest::Url;
use std::{
    collections::HashMap,
    net::IpAddr,
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

#[cfg(target_os = "macos")]
mod macos;
#[cfg(test)]
mod tests;
#[cfg(windows)]
mod windows;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RouteError {
    InvalidConfiguration,
    Discovery,
    UnsupportedAutomatic,
    Timeout,
    Closed,
    Capacity,
}
impl std::fmt::Display for RouteError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::InvalidConfiguration => "Invalid proxy configuration",
            Self::Discovery => "System proxy discovery or evaluation failed",
            Self::UnsupportedAutomatic => {
                "Automatic proxy configuration is unsupported on this platform"
            }
            Self::Timeout => "System proxy operation timed out",
            Self::Closed => "Network policy is closed",
            Self::Capacity => "Automatic proxy resolution is at capacity",
        })
    }
}
impl std::error::Error for RouteError {}
impl RouteError {
    pub fn is_timeout(&self) -> bool {
        *self == Self::Timeout
    }
}

#[derive(Clone, Default)]
struct Settings {
    http: Option<Url>,
    https: Option<Url>,
    all: Option<Url>,
    bypass: Vec<Rule>,
    simple: bool,
}
#[derive(Clone)]
struct Configuration {
    direct: bool,
    settings: Settings,
    environment: bool,
}
impl Configuration {
    fn read(mut get: impl FnMut(&str) -> Option<String>) -> Result<Self, RouteError> {
        let direct = match get("CLEW_PROXY_MODE")
            .unwrap_or_default()
            .trim()
            .to_ascii_lowercase()
            .as_str()
        {
            "" | "auto" => false,
            "direct" => true,
            _ => return Err(RouteError::InvalidConfiguration),
        };
        if direct {
            return Ok(Self {
                direct,
                settings: Settings::default(),
                environment: false,
            });
        }
        let cgi = get("REQUEST_METHOD").is_some();
        let mut value = |key: &str| {
            get(key)
                .filter(|v| !v.trim().is_empty())
                .or_else(|| get(&key.to_ascii_lowercase()).filter(|v| !v.trim().is_empty()))
                .map(|v| v.trim().to_owned())
        };
        // Match Clew's existing CGI protection: inherited HTTP_PROXY is not an authority.
        let http = if cgi {
            None
        } else {
            value("HTTP_PROXY").and_then(|v| tolerant(proxy_url(&v), "HTTP_PROXY"))
        };
        let https = value("HTTPS_PROXY").and_then(|v| tolerant(proxy_url(&v), "HTTPS_PROXY"));
        let all = value("ALL_PROXY").and_then(|v| tolerant(proxy_url(&v), "ALL_PROXY"));
        let bypass = value("NO_PROXY")
            .unwrap_or_default()
            .split(|c: char| c == ',' || c.is_whitespace())
            .filter(|s| !s.is_empty())
            .filter_map(|s| tolerant(Rule::parse(s, true), "NO_PROXY"))
            .collect();
        let environment = http.is_some() || https.is_some() || all.is_some();
        Ok(Self {
            direct,
            settings: Settings {
                http,
                https,
                all,
                bypass,
                simple: false,
            },
            environment,
        })
    }
}
// Warnings identify only the setting, never its credential-bearing value.
fn tolerant<T>(result: Result<T, RouteError>, setting: &'static str) -> Option<T> {
    result
        .map_err(|_| {
            static WARNED: OnceLock<Mutex<std::collections::HashSet<&'static str>>> =
                OnceLock::new();
            if WARNED
                .get_or_init(Default::default)
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .insert(setting)
            {
                tracing::warn!(setting, "Ignoring invalid proxy setting entry");
            }
        })
        .ok()
}
fn proxy_url(raw: &str) -> Result<Url, RouteError> {
    let normalized = if raw.contains("://") {
        raw.to_owned()
    } else {
        format!("http://{raw}")
    };
    let mut url = Url::parse(&normalized).map_err(|_| RouteError::InvalidConfiguration)?;
    if !matches!(
        url.scheme(),
        "http" | "https" | "socks" | "socks5" | "socks5h"
    ) || url.host().is_none()
        || !matches!(url.path(), "" | "/")
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err(RouteError::InvalidConfiguration);
    }
    if matches!(url.scheme(), "socks" | "socks5") {
        url.set_scheme("socks5h")
            .map_err(|_| RouteError::InvalidConfiguration)?;
    }
    Ok(url)
}
fn host(url: &Url) -> String {
    url.host_str()
        .unwrap_or_default()
        .trim_matches(['[', ']'])
        .trim_end_matches('.')
        .to_ascii_lowercase()
}
fn loopback(host: &str) -> bool {
    host == "localhost"
        || host.parse::<IpAddr>().is_ok_and(|ip| match ip {
            IpAddr::V4(ip) => ip.is_loopback(),
            IpAddr::V6(ip) => {
                ip.is_loopback() || ip.to_ipv4_mapped().is_some_and(|ip| ip.is_loopback())
            }
        })
}
#[derive(Clone)]
enum Rule {
    Any,
    Simple,
    Network(ipnet::IpNet),
    Host {
        pattern: String,
        port: Option<u16>,
        subdomains: bool,
    },
}
impl Rule {
    fn parse(raw: &str, environment: bool) -> Result<Self, RouteError> {
        let raw = raw.trim().to_ascii_lowercase();
        if raw == "*" {
            return Ok(Self::Any);
        }
        if raw == "<local>" {
            return Ok(Self::Simple);
        }
        if raw.is_empty()
            || raw
                .chars()
                .any(|c| c.is_whitespace() || "@#\\".contains(c) || (environment && c == '?'))
        {
            return Err(RouteError::InvalidConfiguration);
        }
        if let Some((network, prefix)) = raw.split_once('/') {
            let network = if network.chars().all(|c| c.is_ascii_digit() || c == '.')
                && network.split('.').count() < 4
            {
                let mut parts = network.split('.').collect::<Vec<_>>();
                while parts.len() < 4 {
                    parts.push("0")
                }
                parts.join(".")
            } else {
                network.to_owned()
            };
            return format!("{network}/{prefix}")
                .parse()
                .map(Self::Network)
                .map_err(|_| RouteError::InvalidConfiguration);
        }
        let (name, port) = if raw.starts_with('[') {
            let end = raw.find(']').ok_or(RouteError::InvalidConfiguration)?;
            let tail = &raw[end + 1..];
            let port = if tail.is_empty() {
                None
            } else {
                Some(
                    tail.strip_prefix(':')
                        .ok_or(RouteError::InvalidConfiguration)?
                        .parse::<u16>()
                        .map_err(|_| RouteError::InvalidConfiguration)?,
                )
            };
            (&raw[1..end], port)
        } else if raw.parse::<IpAddr>().is_err() && raw.contains(':') {
            let (name, port) = raw.rsplit_once(':').unwrap();
            (
                name,
                Some(
                    port.parse::<u16>()
                        .map_err(|_| RouteError::InvalidConfiguration)?,
                ),
            )
        } else {
            (raw.as_str(), None)
        };
        if port == Some(0) {
            return Err(RouteError::InvalidConfiguration);
        }
        let subdomains = environment || name.starts_with('.');
        let name = name.trim_start_matches('.').trim_end_matches('.');
        let pattern = if let Ok(ip) = name.parse::<IpAddr>() {
            ip.to_string()
        } else {
            // URL's IDNA normalization applies to each wildcard-separated component.
            name.split_inclusive(['*', '?'])
                .map(|part| {
                    let literal = part.trim_end_matches(['*', '?']);
                    let suffix = &part[literal.len()..];
                    if literal.is_empty() {
                        Ok(suffix.to_owned())
                    } else {
                        url::Host::parse(literal)
                            .map(|h| format!("{h}{suffix}"))
                            .map_err(|_| RouteError::InvalidConfiguration)
                    }
                })
                .collect::<Result<Vec<_>, _>>()?
                .join("")
        };
        if pattern.is_empty() {
            return Err(RouteError::InvalidConfiguration);
        }
        Ok(Self::Host {
            pattern,
            port,
            subdomains,
        })
    }
    fn matches(&self, name: &str, port: u16) -> bool {
        match self {
            Self::Any => true,
            Self::Simple => !name.contains('.') && name.parse::<IpAddr>().is_err(),
            Self::Network(net) => name.parse::<IpAddr>().is_ok_and(|ip| net.contains(&ip)),
            Self::Host {
                pattern,
                port: expected,
                subdomains,
            } => {
                expected.is_none_or(|p| p == port)
                    && (glob(pattern, name)
                        || (*subdomains
                            && !pattern.contains(['*', '?'])
                            && name.ends_with(&format!(".{pattern}"))))
            }
        }
    }
}
fn glob(pattern: &str, value: &str) -> bool {
    let (p, v) = (pattern.as_bytes(), value.as_bytes());
    let (mut i, mut j, mut star, mut retry) = (0, 0, None, 0);
    while j < v.len() {
        if i < p.len() && (p[i] == b'?' || p[i] == v[j]) {
            i += 1;
            j += 1
        } else if i < p.len() && p[i] == b'*' {
            star = Some(i);
            i += 1;
            retry = j
        } else if let Some(s) = star {
            retry += 1;
            j = retry;
            i = s + 1
        } else {
            return false;
        }
    }
    while i < p.len() && p[i] == b'*' {
        i += 1
    }
    i == p.len()
}

struct Policy {
    settings: Settings,
    environment: bool,
    automatic: Option<String>,
    scope: &'static str,
}
impl Policy {
    fn static_route(&self, url: &Url) -> Option<Url> {
        if url.scheme() == "https" {
            self.settings
                .https
                .clone()
                .or_else(|| self.settings.all.clone())
                .or_else(|| {
                    self.environment
                        .then(|| self.settings.http.clone())
                        .flatten()
                })
        } else {
            self.settings
                .http
                .clone()
                .or_else(|| self.settings.all.clone())
        }
    }
    fn bypass(&self, url: &Url) -> bool {
        let name = host(url);
        loopback(&name)
            || (self.settings.simple && !name.contains('.') && name.parse::<IpAddr>().is_err())
            || self
                .settings
                .bypass
                .iter()
                .any(|r| r.matches(&name, url.port_or_known_default().unwrap_or(0)))
    }
}
// Native WinHTTP discovery/evaluation can outlive the caller's deadline. Do
// not attach it to Tokio's blocking pool (runtime drop joins that pool). Each
// detached thread retains a slot until it actually exits, so timeout/retry cannot
// grow an unbounded set of native calls. Threads only discover/evaluate routes;
// they never dispatch the caller's request.
struct NativeWorkers {
    slots: Arc<tokio::sync::Semaphore>,
}
impl NativeWorkers {
    fn new(capacity: usize) -> Self {
        Self {
            slots: Arc::new(tokio::sync::Semaphore::new(capacity)),
        }
    }
    async fn run<T: Send + 'static>(
        &self,
        deadline: Duration,
        work: impl FnOnce() -> Result<T, RouteError> + Send + 'static,
    ) -> Result<T, RouteError> {
        let until = tokio::time::Instant::now() + deadline;
        let permit = tokio::time::timeout_at(until, self.slots.clone().acquire_owned())
            .await
            .map_err(|_| RouteError::Timeout)?
            .map_err(|_| RouteError::Closed)?;
        let (tx, rx) = tokio::sync::oneshot::channel();
        std::thread::Builder::new()
            .name("clew-proxy-native".into())
            .spawn(move || {
                let _permit = permit;
                let _ = tx.send(work());
            })
            .map_err(|_| RouteError::Discovery)?;
        tokio::time::timeout_at(until, rx)
            .await
            .map_err(|_| RouteError::Timeout)?
            .map_err(|_| RouteError::Discovery)?
    }
}
fn native_workers() -> &'static NativeWorkers {
    static WORKERS: OnceLock<NativeWorkers> = OnceLock::new();
    WORKERS.get_or_init(|| NativeWorkers::new(8))
}
async fn discover(config: Configuration) -> Result<Arc<Policy>, RouteError> {
    if config.direct || config.environment {
        return Ok(Arc::new(Policy {
            settings: config.settings,
            environment: config.environment,
            automatic: None,
            scope: if config.direct {
                "direct"
            } else {
                "environment"
            },
        }));
    }
    let discovered = native_workers()
        .run(Duration::from_secs(15), system_policy)
        .await;
    #[cfg(windows)]
    let discovered = match discovered {
        Ok(policy) => Ok(policy),
        Err(error) => {
            tracing::warn!(%error, "System automatic proxy unavailable; reading static configuration");
            native_workers()
                .run(Duration::from_secs(5), windows::read_stdio)
                .await
                .or_else(|_| {
                    Ok::<_, RouteError>(Policy {
                        settings: Settings::default(),
                        environment: false,
                        automatic: None,
                        scope: "current-user-lan",
                    })
                })
        }
    };
    let mut policy = discovered?;
    policy.settings.bypass.extend(config.settings.bypass);
    Ok(Arc::new(policy))
}
fn system_policy() -> Result<Policy, RouteError> {
    #[cfg(target_os = "macos")]
    {
        macos::read()
    }
    #[cfg(windows)]
    {
        windows::read()
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        Ok(Policy {
            settings: Settings::default(),
            environment: false,
            automatic: None,
            scope: "unsupported-platform-direct",
        })
    }
}
// A caller may cancel or drop its entire runtime. Only the long-lived host
// runtime polls native work and its timers; callers share the JoinHandle result.
// The separate driver settles the cached result even if all callers disappear.
fn driven<T: Clone + Send + Sync + 'static>(
    host: &tokio::runtime::Handle,
    future: impl std::future::Future<Output = (Instant, Result<T, RouteError>)> + Send + 'static,
) -> Timed<T> {
    let task = host.spawn(future);
    let pending = async move {
        task.await
            .unwrap_or_else(|_| (Instant::now(), Err(RouteError::Closed)))
    }
    .boxed()
    .shared();
    host.spawn(pending.clone());
    pending
}
type Timed<T> = Shared<BoxFuture<'static, (Instant, Result<T, RouteError>)>>;
#[derive(Default)]
struct State {
    policy: Option<Timed<Arc<Policy>>>,
    routes: HashMap<String, Timed<Option<Url>>>,
}
pub struct PolicyOwner {
    configuration: Option<Result<Configuration, RouteError>>,
    state: Mutex<State>,
    closed: AtomicBool,
    host: Option<tokio::runtime::Handle>,
    #[cfg(test)]
    resolver: Option<fn(String, String) -> BoxFuture<'static, Result<Option<Url>, RouteError>>>,
}
impl Default for PolicyOwner {
    fn default() -> Self {
        Self {
            configuration: None,
            ..Self::new(Ok(Configuration {
                direct: true,
                settings: Settings::default(),
                environment: false,
            }))
        }
    }
}
impl PolicyOwner {
    fn new(configuration: Result<Configuration, RouteError>) -> Self {
        Self {
            configuration: Some(configuration),
            state: Mutex::new(State::default()),
            closed: AtomicBool::new(false),
            host: None,
            #[cfg(test)]
            resolver: None,
        }
    }
    fn host_handle(&self) -> tokio::runtime::Handle {
        self.host
            .clone()
            .unwrap_or_else(tokio::runtime::Handle::current)
    }
    pub async fn route(&self, url: &Url) -> Result<Option<Url>, RouteError> {
        if self.closed.load(Ordering::Acquire) {
            return Err(RouteError::Closed);
        }
        if !matches!(url.scheme(), "http" | "https") {
            return Err(RouteError::InvalidConfiguration);
        }
        if loopback(&host(url)) {
            return Ok(None);
        }
        let pending = {
            let mut state = self.state.lock().unwrap();
            if self.closed.load(Ordering::Acquire) {
                return Err(RouteError::Closed);
            }
            let expired = state
                .policy
                .as_ref()
                .and_then(|f| f.peek())
                .is_some_and(|(at, r)| {
                    at.elapsed() >= Duration::from_secs(if r.is_ok() { 30 } else { 5 })
                });
            if expired {
                state.policy = None;
                state.routes.clear();
            }
            state
                .policy
                .get_or_insert_with(|| {
                    let c = self
                        .configuration
                        .clone()
                        .unwrap_or_else(|| Configuration::read(|key| std::env::var(key).ok()));
                    driven(&self.host_handle(), async move {
                        let result = match c {
                            Ok(c) => discover(c).await,
                            Err(e) => Err(e),
                        };
                        (Instant::now(), result)
                    })
                })
                .clone()
        };
        let (_, policy) = pending.await;
        let policy = policy?;
        if self.closed.load(Ordering::Acquire) {
            return Err(RouteError::Closed);
        }
        if policy.bypass(url) {
            return Ok(None);
        }
        let Some(pac) = policy.automatic.clone() else {
            return Ok(policy.static_route(url));
        };
        let key = url.as_str().to_owned();
        #[cfg(test)]
        let resolver = self.resolver;
        let pending = {
            let mut state = self.state.lock().unwrap();
            if self.closed.load(Ordering::Acquire) {
                return Err(RouteError::Closed);
            }
            let expired = state
                .routes
                .get(&key)
                .and_then(|f| f.peek())
                .is_some_and(|(at, r)| {
                    at.elapsed() >= Duration::from_secs(if r.is_ok() { 60 } else { 5 })
                });
            if expired {
                state.routes.remove(&key);
            }
            if !state.routes.contains_key(&key) && state.routes.len() >= 256 {
                let settled = state
                    .routes
                    .iter()
                    .find(|(_, f)| f.peek().is_some())
                    .map(|(k, _)| k.clone());
                if let Some(k) = settled {
                    state.routes.remove(&k);
                } else {
                    return Err(RouteError::Capacity);
                }
            }
            state
                .routes
                .entry(key.clone())
                .or_insert_with(|| {
                    driven(&self.host_handle(), async move {
                        #[cfg(test)]
                        let result = match resolver {
                            Some(resolve) => resolve(pac, key).await,
                            None => automatic_route(pac, key).await,
                        };
                        #[cfg(not(test))]
                        let result = automatic_route(pac, key).await;
                        (Instant::now(), result)
                    })
                })
                .clone()
        };
        let (_, result) = pending.await;
        if self.closed.load(Ordering::Acquire) {
            return Err(RouteError::Closed);
        }
        result.or_else(|error| {
            tracing::warn!(%error, "Automatic proxy evaluation unavailable; using static proxy or direct route");
            Ok(policy.static_route(url))
        })
    }
    pub async fn close(&self) {
        self.closed.store(true, Ordering::Release);
        let (policy, routes) = {
            let mut s = self.state.lock().unwrap();
            (
                s.policy.take(),
                s.routes.drain().map(|(_, v)| v).collect::<Vec<_>>(),
            )
        };
        if let Some(p) = policy {
            let _ = p.await;
        }
        futures::future::join_all(routes).await;
    }
}
async fn automatic_route(pac: String, target: String) -> Result<Option<Url>, RouteError> {
    #[cfg(windows)]
    {
        native_workers()
            .run(Duration::from_secs(12), move || {
                windows::resolve(&pac, &target)
            })
            .await
    }
    #[cfg(target_os = "macos")]
    {
        let _ = pac;
        native_workers()
            .run(Duration::from_secs(12), move || macos::resolve(&target))
            .await
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        let _ = (pac, target);
        Err(RouteError::UnsupportedAutomatic)
    }
}
static OWNER: OnceLock<PolicyOwner> = OnceLock::new();
static HOST_RUNTIME: OnceLock<tokio::runtime::Handle> = OnceLock::new();
/// Called at application entry, before network use, while inside the runtime
/// that lives for the process. Short-lived synchronous tool runtimes can then
/// cancel requests without cancelling discovery or PAC work shared by the host.
pub fn bind_host_runtime() {
    let _ = HOST_RUNTIME.set(tokio::runtime::Handle::current());
}
pub async fn route(url: &Url) -> Result<Option<Url>, RouteError> {
    OWNER
        .get_or_init(|| {
            let mut owner = PolicyOwner::default();
            owner.host = HOST_RUNTIME.get().cloned();
            owner
        })
        .route(url)
        .await
}
pub async fn close() {
    if let Some(owner) = OWNER.get() {
        owner.close().await
    }
}

#[cfg(any(windows, test))]
fn parse_settings(proxy: &str, bypass: &str) -> Result<Settings, RouteError> {
    let mut settings = Settings::default();
    if proxy.contains('=') {
        for part in proxy.split(';').map(str::trim).filter(|s| !s.is_empty()) {
            let Some((key, value)) = part.split_once('=') else {
                tracing::warn!("Ignoring malformed system proxy entry");
                continue;
            };
            let key = key.trim().to_ascii_lowercase();
            let target = match key.as_str() {
                "http" => &mut settings.http,
                "https" => &mut settings.https,
                "socks" | "socks5" | "socks5h" => &mut settings.all,
                _ => continue,
            };
            if target.is_some() {
                continue;
            }
            let value = value.trim();
            let value = if !value.contains("://") && key.starts_with("socks") {
                format!("socks5h://{value}")
            } else {
                value.to_owned()
            };
            *target = tolerant(proxy_url(&value), "system proxy");
        }
    } else if !proxy.trim().is_empty() {
        settings.http = tolerant(proxy_url(proxy.trim()), "system proxy");
        settings.https = settings.http.clone();
    }
    settings.bypass = bypass
        .split(';')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .filter_map(|s| tolerant(Rule::parse(s, false), "system bypass"))
        .collect();
    Ok(settings)
}
#[cfg(any(windows, test))]
fn pac_route(raw: &str, target: &str) -> Result<Option<Url>, RouteError> {
    let target = Url::parse(target).map_err(|_| RouteError::Discovery)?;
    for entry in raw.split(';').map(str::trim).filter(|s| !s.is_empty()) {
        let entry = if let Some((scheme, value)) = entry.split_once('=') {
            if !scheme.eq_ignore_ascii_case(target.scheme()) {
                continue;
            }
            value
        } else {
            entry
        };
        if entry.eq_ignore_ascii_case("DIRECT") {
            return Ok(None);
        }
        let (scheme, address) = if let Some((kind, address)) = entry.split_once(' ') {
            match kind.to_ascii_uppercase().as_str() {
                "PROXY" | "HTTP" => ("http", address),
                "HTTPS" => ("https", address),
                "SOCKS" | "SOCKS5" => ("socks5h", address),
                _ => return Err(RouteError::Discovery),
            }
        } else {
            ("http", entry)
        };
        return proxy_url(&if address.contains("://") {
            address.to_owned()
        } else {
            format!("{scheme}://{address}")
        })
        .map(Some);
    }
    Err(RouteError::Discovery)
}

/// Children can only receive fixed routes whose system bypass can be expressed
/// without changing its meaning. PAC and complex wildcard rules stay host-only.
#[cfg(windows)]
pub(crate) fn stdio_system_proxy_env() -> Vec<(String, String)> {
    let Ok(config) = Configuration::read(|key| std::env::var(key).ok()) else {
        return Vec::new();
    };
    if config.direct || config.environment {
        return Vec::new();
    }
    let Ok(policy) = windows::read_stdio() else {
        return Vec::new();
    };
    child_proxy_env(policy.settings, config.settings.bypass)
}
#[cfg(any(windows, test))]
fn child_proxy_env(settings: Settings, inherited_bypass: Vec<Rule>) -> Vec<(String, String)> {
    let mut bypass = Vec::new();
    for rule in settings.bypass.iter().chain(inherited_bypass.iter()) {
        match rule {
            Rule::Any => bypass.push("*".to_owned()),
            Rule::Network(net) => bypass.push(net.to_string()),
            Rule::Host {
                pattern,
                port: None,
                subdomains,
            } if !pattern.contains(['*', '?'])
                && (*subdomains || pattern.parse::<IpAddr>().is_ok()) =>
            {
                bypass.push(pattern.clone());
            }
            // NO_PROXY bare/.domain also bypasses the apex and subdomains. It
            // cannot preserve system exact-host or wildcard-subdomains-only rules.
            _ => tracing::warn!("Skipping system bypass rule not representable in NO_PROXY"),
        }
    }
    let mut result = Vec::new();
    for (key, value) in [
        ("HTTP_PROXY", settings.http.or_else(|| settings.all.clone())),
        ("HTTPS_PROXY", settings.https.or(settings.all)),
    ] {
        if let Some(url) = value {
            result.push((key.to_owned(), url.to_string()))
        }
    }
    if !result.is_empty() && !bypass.is_empty() {
        result.push(("NO_PROXY".into(), bypass.join(",")))
    }
    result
}

/// Credential-free view of an already resolved policy; never initiates I/O.
#[derive(Debug, Clone)]
pub struct Diagnostics {
    pub mode: &'static str,
    pub source: &'static str,
    pub scope: &'static str,
    pub http: Option<String>,
    pub https: Option<String>,
    pub fallback: Option<String>,
    pub bypass_rules: usize,
}
impl PolicyOwner {
    pub fn diagnostics(&self) -> Option<Diagnostics> {
        let state = self.state.lock().unwrap();
        let (_, result) = state.policy.as_ref()?.peek()?;
        let policy = result.as_ref().ok()?;
        let endpoint = |value: &Option<Url>| {
            value.as_ref().map(|url| {
                format!(
                    "{}://{}{}",
                    url.scheme(),
                    url.host_str().unwrap_or_default(),
                    url.port().map(|p| format!(":{p}")).unwrap_or_default()
                )
            })
        };
        Some(Diagnostics {
            mode: if policy.scope == "direct" {
                "direct"
            } else {
                "auto"
            },
            source: if policy.environment {
                "environment"
            } else if policy.scope == "direct" || policy.scope == "unsupported-platform-direct" {
                "direct"
            } else {
                "system"
            },
            scope: policy.scope,
            http: endpoint(&policy.settings.http),
            https: endpoint(&policy.settings.https),
            fallback: endpoint(&policy.settings.all),
            bypass_rules: policy.settings.bypass.len(),
        })
    }
}
pub fn diagnostics() -> Option<Diagnostics> {
    OWNER.get()?.diagnostics()
}

#[cfg(test)]
pub(crate) fn is_loopback_url(url: &Url) -> bool {
    loopback(&host(url))
}
