//! OAuth keeps URL admission on both routes and guards DNS for direct HTTPS.

use super::OAuthError;
use crate::mcp::http_route::{CONNECT_TIMEOUT, Failure, WireClient};
use futures::TryStreamExt;
use reqwest::{
    Client, Method, Response,
    dns::{Addrs, Name, Resolve, Resolving},
    redirect::Policy,
};
use std::{fmt, io, net::IpAddr, sync::Arc};
use tracing::instrument::WithSubscriber;
use url::{Host, Url};

const MAX_RESPONSE: usize = 64 * 1024;
const MAX_REQUEST: usize = 32 * 1024;
const MAX_URL: usize = 4096;

#[derive(Clone)]
pub(super) struct Http {
    client: WireClient,
    #[cfg(test)]
    allow_fixture_loopback: bool,
}

/// Only Clew-owned callers may select a scope. A discovered URL cannot
/// authorize its own DNS answers. URL literals still use strict_endpoint.
pub(in crate::mcp) enum FakeIpScope {
    Catalog,
    GithubDevice,
    Google,
    BuiltinOAuth(url::Origin),
}

impl FakeIpScope {
    pub(in crate::mcp) fn accepts(&self, url: &Url) -> bool {
        if url.scheme() != "https" || url.port().is_some() {
            return false;
        }
        match self {
            Self::Catalog => crate::plugins::CATALOG
                .iter()
                .any(|entry| entry.endpoint == url.as_str()),
            Self::GithubDevice => url.domain() == Some("github.com"),
            Self::Google => matches!(
                url.domain(),
                Some(
                    "accounts.google.com"
                        | "oauth2.googleapis.com"
                        | "www.googleapis.com"
                        | "gmail.googleapis.com"
                )
            ),
            Self::BuiltinOAuth(origin) => url.origin() == *origin,
        }
    }
}

fn direct_client(allow_fake_ip: bool) -> Result<Client, OAuthError> {
    Client::builder()
        .https_only(true)
        .no_proxy()
        .redirect(Policy::none())
        .retry(reqwest::retry::never())
        .dns_resolver(Arc::new(PublicResolver { allow_fake_ip }))
        .connect_timeout(CONNECT_TIMEOUT)
        .build()
        .map_err(|_| OAuthError::DiscoveryUnavailable)
}

pub(in crate::mcp) fn build_resource_client(
    scope: Option<FakeIpScope>,
) -> Result<WireClient, OAuthError> {
    // A resolver sees only a hostname. Select the connection pool using the
    // full URL, so a different port or a discovered issuer stays strict.
    let scoped = match scope {
        Some(scope) => Some((scope, direct_client(true)?)),
        None => None,
    };
    WireClient::public(direct_client(false)?, scoped).map_err(http_failure)
}

/// Catalog URLs keep the caller's query through the guarded HTTPS route,
/// without an OAuth header or redirect. Issuer validation is unchanged.
pub(crate) fn public_metadata_url(raw: &str) -> Option<Url> {
    public_https_endpoint(parse_endpoint_with_fragment(raw).ok()?).ok()
}

pub(crate) async fn fetch_public_metadata(raw: &str) -> Result<Response, OAuthError> {
    let mut url = public_metadata_url(raw).ok_or(OAuthError::PolicyDenied)?;
    // Fragments are client-only and never part of an HTTP request/signature.
    // The configured source retains its original spelling.
    url.set_fragment(None);
    Http::new(None)?
        .send(Method::GET, &url, Default::default(), Vec::new())
        .await
}

impl Http {
    pub(super) fn new(scope: Option<FakeIpScope>) -> Result<Self, OAuthError> {
        Ok(Self {
            client: build_resource_client(scope)?,
            #[cfg(test)]
            allow_fixture_loopback: false,
        })
    }

    #[cfg(test)]
    pub(super) fn for_tests(client: Client) -> Self {
        Self {
            client: client.into(),
            allow_fixture_loopback: true,
        }
    }

    pub(super) fn endpoint(&self, raw: &str) -> Result<Url, OAuthError> {
        #[cfg(test)]
        if self.allow_fixture_loopback {
            let url = parse_endpoint(raw)?;
            if url.scheme() == "http" && url.host_str() == Some("127.0.0.1") {
                return Ok(url);
            }
        }
        strict_endpoint(raw)
    }

    /// Admit the authorization URL by the same user-selected route policy.
    /// The system browser still owns its network connection; this does not
    /// configure the browser or promise that it shares Clew's proxy settings.
    pub(super) async fn check_browser_endpoint(&self, url: &Url) -> Result<(), OAuthError> {
        self.endpoint(url.as_str())?;
        #[cfg(test)]
        if self.allow_fixture_loopback && url.host_str() == Some("127.0.0.1") {
            return Ok(());
        }
        if self.client.has_configured_proxy_for(url) {
            return Ok(());
        }
        if let Some(Host::Domain(domain)) = url.host() {
            resolve_public(domain, self.client.allows_fake_ip(url))
                .await
                .map_err(|error| match error {
                    PublicDnsFailure::Lookup => OAuthError::NetworkDns,
                    PublicDnsFailure::NonPublic => OAuthError::NetworkPublicDns,
                })?;
        }
        Ok(())
    }

    pub(super) async fn send(
        &self,
        method: Method,
        url: &Url,
        headers: reqwest::header::HeaderMap,
        body: Vec<u8>,
    ) -> Result<Response, OAuthError> {
        self.send_inner(method, url, headers, body, false).await
    }

    pub(super) async fn send_inner(
        &self,
        method: Method,
        url: &Url,
        headers: reqwest::header::HeaderMap,
        body: Vec<u8>,
        rotating: bool,
    ) -> Result<Response, OAuthError> {
        // Validate immediately before sending, even for deserialized stores.
        self.endpoint(url.as_str())?;
        if body.len() > MAX_REQUEST {
            return Err(OAuthError::InvalidConfiguration);
        }
        let request = self
            .client
            .request(method, url.clone())
            .headers(headers)
            .body(body);
        let response = self
            .client
            .send(request)
            .with_subscriber(quiet())
            .await
            .map_err(|error| {
                if rotating {
                    rotation_failure(error)
                } else {
                    http_failure(error)
                }
            })?;
        if response.status().is_redirection() {
            return Err(if rotating {
                OAuthError::RefreshUnconfirmed
            } else {
                OAuthError::PolicyDenied
            });
        }
        Ok(response)
    }

    pub(super) async fn oauth2(
        &self,
        request: oauth2::HttpRequest,
        rotating: bool,
    ) -> Result<oauth2::HttpResponse, OAuthError> {
        let (parts, body) = request.into_parts();
        let url = self.endpoint(&parts.uri.to_string())?;
        let response = self
            .send_inner(parts.method, &url, parts.headers, body, rotating)
            .await?;
        let mut reply = oauth2::http::Response::builder().status(response.status());
        if let Some(content_type) = response.headers().get(reqwest::header::CONTENT_TYPE) {
            reply = reply.header(reqwest::header::CONTENT_TYPE, content_type);
        }
        let failed = if rotating {
            OAuthError::RefreshUnconfirmed
        } else {
            OAuthError::DiscoveryUnavailable
        };
        reply
            .body(bytes(response).await.map_err(|_| failed)?)
            .map_err(|_| failed)
    }
}

// Only connector failures prove that no grant reached the token endpoint.
// A proxy error after CONNECT, like a truncated response, is ambiguous.
fn rotation_failure(error: Failure) -> OAuthError {
    match error {
        Failure::Dns
        | Failure::NonPublic
        | Failure::UnsupportedProxy
        | Failure::Proxy
        | Failure::Connect
        | Failure::ConnectTimeout => http_failure(error),
        _ => OAuthError::RefreshUnconfirmed,
    }
}

fn http_failure(error: Failure) -> OAuthError {
    match error {
        Failure::Dns => OAuthError::NetworkDns,
        Failure::NonPublic => OAuthError::NetworkPublicDns,
        Failure::Proxy | Failure::ProxyResponse | Failure::UnsupportedProxy => {
            OAuthError::NetworkProxy
        }
        Failure::Timeout | Failure::ConnectTimeout => OAuthError::Timeout,
        Failure::Connect | Failure::Unavailable => OAuthError::DiscoveryUnavailable,
    }
}

fn quiet() -> tracing::Dispatch {
    tracing::Dispatch::new(tracing::subscriber::NoSubscriber::default())
}

pub(super) async fn bytes(response: Response) -> Result<Vec<u8>, OAuthError> {
    let read = async {
        if response
            .content_length()
            .is_some_and(|n| n > MAX_RESPONSE as u64)
        {
            return Err(OAuthError::DiscoveryUnavailable);
        }
        let mut chunks = response.bytes_stream();
        let mut body = Vec::new();
        while let Some(chunk) = chunks
            .try_next()
            .await
            .map_err(|_| OAuthError::DiscoveryUnavailable)?
        {
            if chunk.len() > MAX_RESPONSE - body.len() {
                return Err(OAuthError::DiscoveryUnavailable);
            }
            body.extend_from_slice(&chunk);
        }
        Ok(body)
    };
    read.with_subscriber(quiet()).await
}

fn parse_endpoint(raw: &str) -> Result<Url, OAuthError> {
    let url = parse_endpoint_with_fragment(raw)?;
    if url.fragment().is_some() {
        return Err(OAuthError::PolicyDenied);
    }
    Ok(url)
}

fn parse_endpoint_with_fragment(raw: &str) -> Result<Url, OAuthError> {
    if raw.len() > MAX_URL
        || raw
            .bytes()
            .any(|b| b.is_ascii_whitespace() || b.is_ascii_control() || b == b'\\')
    {
        return Err(OAuthError::PolicyDenied);
    }
    let (_, rest) = raw.split_once("://").ok_or(OAuthError::PolicyDenied)?;
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let url = Url::parse(raw).map_err(|_| OAuthError::PolicyDenied)?;
    if authority.is_empty()
        || authority.contains('@')
        || url.host().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.port() == Some(0)
    {
        return Err(OAuthError::PolicyDenied);
    }
    Ok(url)
}

pub(in crate::mcp) fn strict_endpoint(raw: &str) -> Result<Url, OAuthError> {
    public_https_endpoint(parse_endpoint(raw)?)
}

fn public_https_endpoint(url: Url) -> Result<Url, OAuthError> {
    if url.scheme() != "https" {
        return Err(OAuthError::PolicyDenied);
    }
    let allowed = match url.host() {
        Some(Host::Domain(domain)) => public_hostname(domain),
        Some(Host::Ipv4(ip)) => public_address(ip.into()),
        Some(Host::Ipv6(ip)) => public_address(ip.into()),
        None => false,
    };
    allowed.then_some(url).ok_or(OAuthError::PolicyDenied)
}

pub(super) fn strict_issuer(raw: &str) -> Result<Url, OAuthError> {
    let url = strict_endpoint(raw)?;
    if url.query().is_some() {
        return Err(OAuthError::InvalidConfiguration);
    }
    Ok(url)
}

fn public_hostname(value: &str) -> bool {
    let host = value.trim_end_matches('.').to_ascii_lowercase();
    host.contains('.') && !host.ends_with(".localhost") && !host.ends_with(".local")
}

fn public_address(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => {
            let [a, b, c, _] = ip.octets();
            !ip.is_private()
                && !ip.is_loopback()
                && !ip.is_link_local()
                && !ip.is_multicast()
                && !ip.is_broadcast()
                && !ip.is_documentation()
                && a != 0
                && a < 224
                && !(a == 100 && (64..=127).contains(&b))
                && !(a == 169 && b == 254)
                && !(a == 192 && b == 0 && c == 0)
                && !(a == 198 && (18..=19).contains(&b))
        }
        IpAddr::V6(ip) => {
            // Global unicast only; do not admit v4-mapped or transition
            // addresses with a concealed private IPv4 destination.
            let [first, second, ..] = ip.segments();
            (first & 0xe000) == 0x2000
                && first != 0x2002 // 6to4
                && !(first == 0x2001 && second == 0) // Teredo
                && !(first == 0x2001 && second == 0x0db8) // documentation
                && !(first == 0x3fff && second < 0x1000)
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::mcp) enum PublicDnsFailure {
    Lookup,
    NonPublic,
}
impl fmt::Display for PublicDnsFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("public HTTPS DNS verification failed")
    }
}
impl std::error::Error for PublicDnsFailure {}

async fn resolve_public(
    host: &str,
    allow_fake_ip: bool,
) -> Result<Vec<std::net::SocketAddr>, PublicDnsFailure> {
    if !public_hostname(host) {
        return Err(PublicDnsFailure::NonPublic);
    }
    checked_public_addresses(
        tokio::net::lookup_host((host, 0))
            .await
            .map_err(|_| PublicDnsFailure::Lookup)?
            .take(33)
            .collect(),
        allow_fake_ip,
    )
}

fn checked_public_addresses(
    addresses: Vec<std::net::SocketAddr>,
    allow_fake_ip: bool,
) -> Result<Vec<std::net::SocketAddr>, PublicDnsFailure> {
    if addresses.is_empty() {
        return Err(PublicDnsFailure::Lookup);
    }
    let allowed = |ip| {
        public_address(ip)
            || (allow_fake_ip
                && match ip {
                    IpAddr::V4(v4) => matches!(v4.octets(), [198, 18 | 19, _, _]),
                    IpAddr::V6(v6) => v6.is_unique_local(),
                })
    };
    if addresses.len() > 32 || addresses.iter().any(|entry| !allowed(entry.ip())) {
        return Err(PublicDnsFailure::NonPublic);
    }
    Ok(addresses)
}

struct PublicResolver {
    allow_fake_ip: bool,
}

impl Resolve for PublicResolver {
    fn resolve(&self, name: Name) -> Resolving {
        let allow_fake_ip = self.allow_fake_ip;
        Box::pin(async move {
            Ok(Box::new(
                resolve_public(name.as_str(), allow_fake_ip)
                    .await
                    .map_err(io::Error::other)?
                    .into_iter(),
            ) as Addrs)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_proven_pre_dispatch_failures_allow_rotation_retry() {
        for failure in [
            Failure::Timeout,
            Failure::Unavailable,
            Failure::ProxyResponse,
        ] {
            assert_eq!(rotation_failure(failure), OAuthError::RefreshUnconfirmed);
        }
        for failure in [
            Failure::Dns,
            Failure::NonPublic,
            Failure::Connect,
            Failure::ConnectTimeout,
            Failure::UnsupportedProxy,
            Failure::Proxy,
        ] {
            assert_eq!(rotation_failure(failure), http_failure(failure));
        }
    }

    #[test]
    fn fake_ip_is_a_dns_only_exception_for_the_two_tunnel_ranges() {
        let addr = |s: &str| s.parse::<std::net::SocketAddr>().unwrap();
        let tunnel = vec![
            addr("198.18.0.0:0"),
            addr("198.19.255.255:0"),
            addr("[fc00::1]:0"),
            addr("[fdfe:dcba:9876::1]:0"),
        ];
        for answer in &tunnel {
            assert_eq!(
                checked_public_addresses(vec![*answer], false),
                Err(PublicDnsFailure::NonPublic)
            );
            assert_eq!(
                strict_endpoint(&format!(
                    "https://{}/",
                    std::net::SocketAddr::new(answer.ip(), 443)
                )),
                Err(OAuthError::PolicyDenied)
            );
        }
        let mut mixed = tunnel;
        mixed.push(addr("93.184.216.34:0"));
        assert_eq!(
            checked_public_addresses(mixed.clone(), true).unwrap(),
            mixed
        );
        for bad in [
            "127.0.0.1:0",
            "10.1.1.1:0",
            "169.254.169.254:0",
            "[::1]:0",
            "[fe80::1]:0",
            "[::ffff:198.18.0.1]:0",
        ] {
            let mut answers = mixed.clone();
            answers.push(addr(bad));
            assert_eq!(
                checked_public_addresses(answers, true),
                Err(PublicDnsFailure::NonPublic),
                "{bad}"
            );
        }
    }

    #[test]
    fn builtin_dns_scopes_do_not_follow_an_untrusted_destination() {
        let url = |s: &str| Url::parse(s).unwrap();
        let github = Http::new(Some(FakeIpScope::GithubDevice)).unwrap();
        for endpoint in [
            "https://github.com/login/device/code",
            "https://github.com/login/oauth/access_token",
        ] {
            assert!(github.client.allows_fake_ip(&url(endpoint)));
        }
        for endpoint in [
            "https://github.com:8443/login",
            "https://github.com.example.org/login",
            "https://api.githubcopilot.com/mcp/",
        ] {
            assert!(!github.client.allows_fake_ip(&url(endpoint)));
        }
        for host in [
            "accounts.google.com",
            "oauth2.googleapis.com",
            "www.googleapis.com",
            "gmail.googleapis.com",
        ] {
            assert!(FakeIpScope::Google.accepts(&url(&format!("https://{host}/"))));
        }
        assert!(!FakeIpScope::Google.accepts(&url("https://example.googleapis.com/")));
        let catalog = crate::mcp::transport::build_catalog_client().unwrap();
        let strict = build_resource_client(None).unwrap();
        for id in ["github", "context7", "notion"] {
            let mut resource = url(crate::plugins::by_id(id).unwrap().endpoint);
            assert!(catalog.allows_fake_ip(&resource));
            assert!(!strict.allows_fake_ip(&resource));
            resource.set_path("/other");
            assert!(!catalog.allows_fake_ip(&resource));
        }
    }

    #[test]
    fn only_builtin_notion_gets_same_origin_oauth_dns_exception() {
        use crate::mcp::{
            McpOwner,
            oauth::{OAuthBinding, OAuthClient, OAuthConfig},
        };
        let notion = crate::plugins::by_id("notion").unwrap();
        let resource = Url::parse(notion.endpoint).unwrap();
        let binding = OAuthBinding::new(notion.server, &resource, &OAuthConfig::default()).unwrap();
        for owner in [
            McpOwner::Manual,
            McpOwner::ExternalPlugin("notion".into()),
            McpOwner::Plugin("github".into()),
        ] {
            let client = OAuthClient::for_binding(&binding, &owner).unwrap();
            assert!(!client.http.client.allows_fake_ip(&resource));
        }
        let client =
            OAuthClient::for_binding(&binding, &McpOwner::Plugin(notion.id.into())).unwrap();
        for path in [
            "/.well-known/oauth-authorization-server",
            "/authorize",
            "/register",
            "/token",
        ] {
            assert!(
                client
                    .http
                    .client
                    .allows_fake_ip(&resource.join(path).unwrap())
            );
        }
        for endpoint in [
            "https://mcp.notion.com:9443/token",
            "https://mcp.notion.com.example.org/token",
            "https://github.com/token",
        ] {
            assert!(
                !client
                    .http
                    .client
                    .allows_fake_ip(&Url::parse(endpoint).unwrap())
            );
        }
    }

    #[tokio::test]
    async fn oauth_http_and_https_proxies_complete_verified_tls_and_reject_origin_redirects() {
        for scheme in ["http", "https"] {
            for redirect in [false, true] {
                let response: &'static [u8] = if redirect {
                    b"HTTP/1.1 302 Found\r\nLocation: https://localhost/private\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                } else {
                    b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}"
                };
                let (client, worker) = crate::mcp::http_route::fixture::tls_proxy(scheme, response);
                let oauth = Http {
                    client,
                    allow_fixture_loopback: false,
                };
                let url = oauth
                    .endpoint("https://identity.fixture.invalid/metadata")
                    .unwrap();
                let mut headers = reqwest::header::HeaderMap::new();
                headers.insert(
                    reqwest::header::AUTHORIZATION,
                    "Bearer fixture-origin-token".parse().unwrap(),
                );
                let result = oauth.send(Method::GET, &url, headers, vec![]).await;
                if redirect {
                    assert_eq!(result.unwrap_err(), OAuthError::PolicyDenied);
                } else {
                    assert_eq!(bytes(result.unwrap()).await.unwrap(), b"{}");
                    // A dynamic authorization domain is admitted without local
                    // DNS after a real verified-TLS metadata exchange.
                    assert!(
                        oauth
                            .check_browser_endpoint(
                                &oauth
                                    .endpoint("https://login.fixture.invalid/authorize")
                                    .unwrap()
                            )
                            .await
                            .is_ok()
                    );
                }
                let (connect, origin) = worker.join().unwrap();
                assert!(connect.starts_with("CONNECT identity.fixture.invalid:443 HTTP/1.1"));
                assert!(!connect.contains("fixture-origin-token"));
                assert!(origin.starts_with("GET /metadata HTTP/1.1"));
                assert!(
                    origin
                        .to_ascii_lowercase()
                        .contains("authorization: bearer fixture-origin-token")
                );
                assert!(!origin.to_ascii_lowercase().contains("proxy-authorization"));
            }
        }
    }

    #[tokio::test]
    async fn oauth_back_channel_names_proxy_failure_without_sending_credentials() {
        use crate::http_client::ProxySelection;
        use hyper_util::client::proxy::matcher::Matcher;
        use tokio::{
            io::{AsyncReadExt, AsyncWriteExt},
            net::TcpListener,
        };

        let proxy = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = proxy.local_addr().unwrap();
        let direct = Client::builder().no_proxy().build().unwrap();
        let routes = ProxySelection::OS(
            Matcher::builder()
                .https(format!("http://{address}"))
                .build(),
        );
        let oauth = Http {
            client: WireClient::public_for_tests(direct, routes),
            allow_fixture_loopback: false,
        };
        let token = Url::parse("https://token.fixture.invalid/oauth/token").unwrap();
        let mut headers = reqwest::header::HeaderMap::new();
        headers.insert(
            reqwest::header::AUTHORIZATION,
            "Bearer fixture-access-token".parse().unwrap(),
        );
        let tries = async {
            let (mut stream, _) = proxy.accept().await.unwrap();
            let mut request = Vec::new();
            while request.len() < 4096 && !request.ends_with(b"\r\n\r\n") {
                request.push(stream.read_u8().await.unwrap());
            }
            let header = String::from_utf8(request).unwrap();
            assert!(header.starts_with("CONNECT token.fixture.invalid:443 HTTP/1.1"));
            assert!(!header.contains("fake-code-for-offline-fixture"));
            assert!(!header.contains("fixture-access-token"));
            stream
                .write_all(
                    b"HTTP/1.1 407 Proxy Authentication Required\r\nContent-Length: 0\r\n\r\n",
                )
                .await
                .unwrap();
        };
        let (result, ()) = tokio::time::timeout(std::time::Duration::from_secs(4), async {
            tokio::join!(
                oauth.send(
                    Method::POST,
                    &token,
                    headers,
                    b"code=fake-code-for-offline-fixture".to_vec()
                ),
                tries
            )
        })
        .await
        .unwrap();
        assert_eq!(result.unwrap_err(), OAuthError::NetworkProxy);
    }

    #[tokio::test]
    async fn dynamic_oauth_back_channel_roles_keep_their_distinct_hostnames() {
        use crate::http_client::ProxySelection;
        use hyper_util::client::proxy::matcher::Matcher;
        use tokio::{
            io::{AsyncReadExt, AsyncWriteExt},
            net::TcpListener,
        };

        // Exercise the OAuth HTTP entry point for each back-channel role.
        // The fixture rejects CONNECT before TLS; no real login or token is used.
        for (host, path) in [
            (
                "mcp.fixture.invalid",
                "/.well-known/oauth-protected-resource",
            ),
            (
                "identity.fixture.invalid",
                "/.well-known/oauth-authorization-server",
            ),
            ("clients.fixture.invalid", "/register"),
            ("login.fixture.invalid", "/token"),
        ] {
            let proxy = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let address = proxy.local_addr().unwrap();
            let routes = ProxySelection::OS(
                Matcher::builder()
                    .https(format!("http://{address}"))
                    .build(),
            );
            let oauth = Http {
                client: WireClient::public_for_tests(
                    Client::builder().no_proxy().build().unwrap(),
                    routes,
                ),
                allow_fixture_loopback: false,
            };
            let url = Url::parse(&format!("https://{host}{path}")).unwrap();
            let fixture = async {
                let (mut stream, _) = proxy.accept().await.unwrap();
                let mut header = Vec::new();
                while header.len() < 4096 && !header.ends_with(b"\r\n\r\n") {
                    header.push(stream.read_u8().await.unwrap());
                }
                let header = String::from_utf8(header).unwrap();
                assert!(header.starts_with(&format!("CONNECT {host}:443 HTTP/1.1")));
                assert!(!header.contains("synthetic-token"));
                stream
                    .write_all(
                        b"HTTP/1.1 407 Proxy Authentication Required\r\nContent-Length: 0\r\n\r\n",
                    )
                    .await
                    .unwrap();
            };
            let (result, ()) = tokio::time::timeout(std::time::Duration::from_secs(4), async {
                tokio::join!(
                    oauth.send(
                        Method::POST,
                        &url,
                        reqwest::header::HeaderMap::new(),
                        b"synthetic-token".to_vec()
                    ),
                    fixture
                )
            })
            .await
            .unwrap();
            assert_eq!(result.unwrap_err(), OAuthError::NetworkProxy, "{path}");
        }
    }

    #[tokio::test]
    async fn dynamic_browser_endpoint_uses_selected_proxy_policy_without_local_dns() {
        use crate::http_client::ProxySelection;
        use hyper_util::client::proxy::matcher::Matcher;

        for scheme in ["http", "https", "socks5", "socks5h"] {
            let oauth = Http {
                client: WireClient::public_for_tests(
                    Client::builder().no_proxy().build().unwrap(),
                    ProxySelection::OS(
                        Matcher::builder()
                            .https(format!("{scheme}://127.0.0.1:9"))
                            .build(),
                    ),
                ),
                allow_fixture_loopback: false,
            };
            // .invalid has no public destination (or becomes Fake-IP under a
            // local proxy DNS). No connection is made when
            // admitting an authorization URL for explicit browser handoff.
            for raw in [
                "https://login.fixture.invalid/authorize",
                "https://other.fixture.invalid:9443/login",
            ] {
                assert!(
                    oauth
                        .check_browser_endpoint(&Url::parse(raw).unwrap())
                        .await
                        .is_ok(),
                    "{scheme}: {raw}"
                );
            }
            for raw in [
                "http://login.fixture.invalid/authorize",
                "https://localhost/authorize",
                "https://host.local/authorize",
                "https://192.168.1.2/authorize",
                "https://198.18.0.1/authorize",
            ] {
                assert_eq!(
                    oauth
                        .check_browser_endpoint(&Url::parse(raw).unwrap())
                        .await,
                    Err(OAuthError::PolicyDenied)
                );
            }
        }
        // An explicit proxy bypass remains direct, not an authorization
        // exception just because a proxy exists for another destination.
        let oauth = Http {
            client: WireClient::public_for_tests(
                Client::builder().no_proxy().build().unwrap(),
                ProxySelection::OS(
                    Matcher::builder()
                        .https("http://127.0.0.1:9")
                        .no("login.fixture.invalid")
                        .build(),
                ),
            ),
            allow_fixture_loopback: false,
        };
        assert!(matches!(
            oauth
                .check_browser_endpoint(
                    &Url::parse("https://login.fixture.invalid/authorize").unwrap()
                )
                .await,
            Err(OAuthError::NetworkDns | OAuthError::NetworkPublicDns)
        ));
    }

    #[test]
    fn direct_dns_requires_every_answer_to_be_public() {
        let addr = |s: &str| s.parse().unwrap();
        assert!(checked_public_addresses(vec![addr("93.184.216.34:0")], false).is_ok());
        for bad in [
            "192.168.0.4:0",
            "198.19.10.1:0",
            "[::1]:0",
            "[::ffff:169.254.169.254]:0",
        ] {
            assert_eq!(
                checked_public_addresses(vec![addr("93.184.216.34:0"), addr(bad)], false),
                Err(PublicDnsFailure::NonPublic)
            );
        }
        assert_eq!(
            checked_public_addresses(vec![], false),
            Err(PublicDnsFailure::Lookup)
        );
    }

    #[test]
    fn rejects_non_public_oauth_endpoint_urls() {
        for url in [
            "http://issuer.example.com/oauth",
            "https://user:pass@issuer.example.com/oauth",
            "https://@issuer.example.com/oauth",
            "https://localhost./oauth",
            "https://foo.local./oauth",
            "https://127.0.0.1/oauth",
            "https://[::ffff:192.168.10.1]/oauth",
            "https://169.254.169.254/oauth",
            "https://198.18.0.1/oauth",
            "https://198.19.255.254/oauth",
            "https://192.168.1.1/oauth",
            "https://100.65.0.1/oauth",
            "https://224.0.0.1/oauth",
            "https://[2002:c0a8:0101::]/oauth",
            "https://issuer.example.com/oauth#fragment",
        ] {
            assert_eq!(strict_endpoint(url), Err(OAuthError::PolicyDenied), "{url}");
        }
        assert!(strict_endpoint("https://issuer.example.com/oauth").is_ok());
        assert!(strict_issuer("https://issuer.example.com/oauth?does-not-belong=1").is_err());
    }
}
