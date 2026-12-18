//! OAuth keeps URL and DNS admission across direct and guarded proxy routes.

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

pub(in crate::mcp) fn build_resource_client() -> Result<WireClient, OAuthError> {
    let direct = Client::builder()
        .no_proxy()
        .redirect(Policy::none())
        .retry(reqwest::retry::never())
        .dns_resolver(Arc::new(PublicResolver))
        .connect_timeout(CONNECT_TIMEOUT)
        .build()
        .map_err(|_| OAuthError::DiscoveryUnavailable)?;
    WireClient::public(direct).map_err(http_failure)
}

impl Http {
    pub(super) fn new() -> Result<Self, OAuthError> {
        Ok(Self {
            client: build_resource_client()?,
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

    /// The system browser owns its own connection. Screen its destination
    /// before returning the URL; only Clew's back-channel uses our resolver at connect.
    pub(super) async fn check_browser_endpoint(&self, url: &Url) -> Result<(), OAuthError> {
        self.endpoint(url.as_str())?;
        #[cfg(test)]
        if self.allow_fixture_loopback && url.host_str() == Some("127.0.0.1") {
            return Ok(());
        }
        if self.client.uses_official_browser_route(url) {
            return Ok(());
        }
        if let Some(Host::Domain(domain)) = url.host() {
            resolve_public(domain).await.map_err(|error| match error {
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
            .map_err(http_failure)?;
        if response.status().is_redirection() {
            return Err(OAuthError::PolicyDenied);
        }
        Ok(response)
    }

    pub(super) async fn oauth2(
        &self,
        request: oauth2::HttpRequest,
    ) -> Result<oauth2::HttpResponse, OAuthError> {
        let (parts, body) = request.into_parts();
        let url = self.endpoint(&parts.uri.to_string())?;
        let response = self.send(parts.method, &url, parts.headers, body).await?;
        let mut reply = oauth2::http::Response::builder().status(response.status());
        if let Some(content_type) = response.headers().get(reqwest::header::CONTENT_TYPE) {
            reply = reply.header(reqwest::header::CONTENT_TYPE, content_type);
        }
        reply
            .body(bytes(response).await?)
            .map_err(|_| OAuthError::DiscoveryUnavailable)
    }
}

fn http_failure(error: Failure) -> OAuthError {
    match error {
        Failure::Dns => OAuthError::NetworkDns,
        Failure::NonPublic => OAuthError::NetworkPublicDns,
        Failure::Proxy | Failure::UnsupportedProxy => OAuthError::NetworkProxy,
        Failure::Timeout => OAuthError::Timeout,
        Failure::Unavailable => OAuthError::DiscoveryUnavailable,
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
        || url.fragment().is_some()
        || url.port() == Some(0)
    {
        return Err(OAuthError::PolicyDenied);
    }
    Ok(url)
}

pub(in crate::mcp) fn strict_endpoint(raw: &str) -> Result<Url, OAuthError> {
    let url = parse_endpoint(raw)?;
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

pub(in crate::mcp) async fn resolve_public(
    host: &str,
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
    )
}

pub(in crate::mcp) fn checked_public_addresses(
    addresses: Vec<std::net::SocketAddr>,
) -> Result<Vec<std::net::SocketAddr>, PublicDnsFailure> {
    if addresses.is_empty() {
        return Err(PublicDnsFailure::Lookup);
    }
    if addresses.len() > 32 || addresses.iter().any(|entry| !public_address(entry.ip())) {
        return Err(PublicDnsFailure::NonPublic);
    }
    Ok(addresses)
}

struct PublicResolver;

impl Resolve for PublicResolver {
    fn resolve(&self, name: Name) -> Resolving {
        Box::pin(async move {
            Ok(Box::new(
                resolve_public(name.as_str())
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
        let token = Url::parse("https://93.184.216.34/oauth/token").unwrap();
        let tries = async {
            let (mut stream, _) = proxy.accept().await.unwrap();
            let mut request = Vec::new();
            while request.len() < 4096 && !request.ends_with(b"\r\n\r\n") {
                request.push(stream.read_u8().await.unwrap());
            }
            let header = String::from_utf8(request).unwrap();
            assert!(header.starts_with("CONNECT 93.184.216.34:443 HTTP/1.1"));
            assert!(!header.contains("fake-code-for-offline-fixture"));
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
                    reqwest::header::HeaderMap::new(),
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
    async fn official_notion_oauth_endpoints_use_the_same_domain_proxy_route() {
        use crate::http_client::ProxySelection;
        use hyper_util::client::proxy::matcher::Matcher;
        use tokio::{
            io::{AsyncReadExt, AsyncWriteExt},
            net::TcpListener,
        };

        // Exercise the OAuth HTTP entry point for each back-channel role.
        // The fixture rejects CONNECT before TLS; no real login or token is used.
        for path in [
            "/.well-known/oauth-protected-resource",
            "/.well-known/oauth-authorization-server",
            "/register",
            "/token",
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
            let url = Url::parse(&format!("https://mcp.notion.com{path}")).unwrap();
            oauth
                .check_browser_endpoint(&Url::parse("https://mcp.notion.com/authorize").unwrap())
                .await
                .unwrap();
            let fixture = async {
                let (mut stream, _) = proxy.accept().await.unwrap();
                let mut header = Vec::new();
                while header.len() < 4096 && !header.ends_with(b"\r\n\r\n") {
                    header.push(stream.read_u8().await.unwrap());
                }
                let header = String::from_utf8(header).unwrap();
                assert!(header.starts_with("CONNECT mcp.notion.com:443 HTTP/1.1"));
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

    #[test]
    fn direct_and_proxy_share_all_answers_dns_authority() {
        let addr = |s: &str| s.parse().unwrap();
        assert!(checked_public_addresses(vec![addr("93.184.216.34:0")]).is_ok());
        for bad in [
            "192.168.0.4:0",
            "198.19.10.1:0",
            "[::1]:0",
            "[::ffff:169.254.169.254]:0",
        ] {
            assert_eq!(
                checked_public_addresses(vec![addr("93.184.216.34:0"), addr(bad)]),
                Err(PublicDnsFailure::NonPublic)
            );
        }
        assert_eq!(
            checked_public_addresses(vec![]),
            Err(PublicDnsFailure::Lookup)
        );
    }

    #[test]
    fn rejects_non_public_direct_oauth_endpoints() {
        for url in [
            "http://issuer.example.com/oauth",
            "https://user:pass@issuer.example.com/oauth",
            "https://@issuer.example.com/oauth",
            "https://localhost./oauth",
            "https://foo.local./oauth",
            "https://127.0.0.1/oauth",
            "https://[::ffff:192.168.10.1]/oauth",
            "https://169.254.169.254/oauth",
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
