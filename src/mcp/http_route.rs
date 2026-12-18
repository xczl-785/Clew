//! Dynamic public HTTPS destinations retain Clew DNS admission and pinned IPs
//! through the selected proxy. The existing compiled Notion origin may delegate
//! DNS to that proxy. In both cases TLS still receives the original URI; the
//! HTTP API and TLS trust store remain shared with the direct path.
use crate::http_client::ProxySelection;
use http::Uri;
use hyper_rustls::{HttpsConnector, HttpsConnectorBuilder, MaybeHttpsStream};
use hyper_util::{
    client::legacy::{
        Client as HyperClient,
        connect::{
            HttpConnector,
            proxy::{SocksV5, Tunnel},
        },
    },
    rt::{TokioExecutor, TokioIo},
};
use reqwest::{Client, RequestBuilder, Response, Url};
use std::{
    error::Error,
    future::Future,
    io,
    net::SocketAddr,
    pin::Pin,
    sync::Arc,
    task::{Context, Poll},
    time::Duration,
};
use tokio::net::TcpStream;
use tower_service::Service;

use super::oauth::{PublicDnsFailure, resolve_public, strict_endpoint};

pub(super) const CONNECT_TIMEOUT: Duration = Duration::from_secs(6);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Failure {
    Dns,
    NonPublic,
    UnsupportedProxy,
    Proxy,
    Timeout,
    Unavailable,
}

impl Failure {
    fn reqwest(error: reqwest::Error) -> Self {
        if error.is_timeout() {
            return Self::Timeout;
        }
        if chain_has(&error, PublicDnsFailure::NonPublic) {
            return Self::NonPublic;
        }
        if chain_has(&error, PublicDnsFailure::Lookup) {
            return Self::Dns;
        }
        Self::Unavailable
    }
}

fn chain_has(error: &(dyn Error + 'static), failure: PublicDnsFailure) -> bool {
    let mut node = Some(error);
    while let Some(error) = node {
        if error.downcast_ref::<PublicDnsFailure>() == Some(&failure) {
            return true;
        }
        node = error.source();
    }
    false
}

#[derive(Clone)]
pub(super) enum WireClient {
    Ordinary {
        client: Client,
        proxy: Option<Arc<ProxySelection>>,
    },
    Public(Arc<PublicClient>),
}

impl From<Client> for WireClient {
    fn from(client: Client) -> Self {
        Self::Ordinary {
            client,
            proxy: None,
        }
    }
}

impl WireClient {
    pub(super) fn catalog(client: Client) -> Self {
        Self::Ordinary {
            client,
            proxy: Some(Arc::new(ProxySelection::current())),
        }
    }

    pub(super) fn request(&self, method: reqwest::Method, url: Url) -> RequestBuilder {
        self.inner().request(method, url)
    }

    fn inner(&self) -> &Client {
        match self {
            Self::Public(http) => &http.direct,
            Self::Ordinary { client, .. } => client,
        }
    }

    pub(super) fn public(direct: Client) -> Result<Self, Failure> {
        Ok(Self::Public(Arc::new(PublicClient::new(
            direct,
            ProxySelection::current(),
        )?)))
    }

    #[cfg(test)]
    pub(super) fn public_for_tests(direct: Client, routes: ProxySelection) -> Self {
        Self::Public(Arc::new(PublicClient::new(direct, routes).unwrap()))
    }

    pub(super) async fn send(&self, request: RequestBuilder) -> Result<Response, Failure> {
        let request = request.build().map_err(Failure::reqwest)?;
        if let Self::Public(client) = self {
            return client.execute(request).await;
        }
        let through_proxy = match self {
            Self::Ordinary {
                proxy: Some(proxy), ..
            } => request
                .url()
                .as_str()
                .parse()
                .ok()
                .and_then(|uri| proxy.match_url(&uri))
                .is_some(),
            _ => false,
        };
        self.inner().execute(request).await.map_err(|error| {
            if matches!(self, Self::Ordinary { proxy: None, .. }) {
                return Failure::Unavailable;
            }
            if through_proxy && error.is_connect() && !error.is_timeout() {
                Failure::Proxy
            } else {
                Failure::reqwest(error)
            }
        })
    }

    pub(super) fn uses_official_browser_route(&self, url: &Url) -> bool {
        matches!(self, Self::Public(http) if official_notion(url) && url.as_str().parse().is_ok_and(|uri| http.proxy.match_url(&uri).is_some()))
    }
}

fn official_notion(url: &Url) -> bool {
    url.scheme() == "https"
        && url.host_str() == Some("mcp.notion.com")
        && url.port_or_known_default() == Some(443)
        && url.username().is_empty()
        && url.password().is_none()
}

type ProxyIo = MaybeHttpsStream<TokioIo<TcpStream>>;
type ErrorBox = Box<dyn Error + Send + Sync>;
type PinnedClient = HyperClient<HttpsConnector<PinnedConnector>, reqwest::Body>;

pub(super) struct PublicClient {
    direct: Client,
    proxy: Arc<ProxySelection>,
    proxied: PinnedClient,
}

impl PublicClient {
    fn new(direct: Client, proxy: ProxySelection) -> Result<Self, Failure> {
        let proxy = Arc::new(proxy);
        let upstream = HttpsConnectorBuilder::new()
            .try_with_platform_verifier()
            .map_err(|_| Failure::Unavailable)?
            .https_or_http()
            .enable_http1()
            .build();
        let connector = HttpsConnectorBuilder::new()
            .try_with_platform_verifier()
            .map_err(|_| Failure::Unavailable)?
            .https_only()
            .enable_http1()
            .enable_http2()
            .wrap_connector(PinnedConnector {
                proxy: proxy.clone(),
                upstream,
                #[cfg(test)]
                fixture_dns: None,
            });
        let proxied = HyperClient::builder(TokioExecutor::new())
            .retry_canceled_requests(false)
            .build(connector);
        Ok(Self {
            direct,
            proxy,
            proxied,
        })
    }

    async fn execute(&self, request: reqwest::Request) -> Result<Response, Failure> {
        // The catalog and OAuth both validate at construction. Recheck here:
        // exact immutable data from a caller is not a transport authority.
        strict_endpoint(request.url().as_str()).map_err(|_| Failure::NonPublic)?;
        let uri: Uri = request
            .url()
            .as_str()
            .parse()
            .map_err(|_| Failure::Unavailable)?;
        if self.proxy.match_url(&uri).is_none() {
            return self.direct.execute(request).await.map_err(Failure::reqwest);
        }
        let mut outgoing = http::Request::builder().method(request.method()).uri(uri);
        let headers = outgoing.headers_mut().ok_or(Failure::Unavailable)?;
        *headers = request.headers().clone();
        // The original URI supplies the origin Host; hop credentials belong
        // only to CONNECT/SOCKS, not to the end-to-end request.
        headers.remove(http::header::HOST);
        headers.remove(http::header::PROXY_AUTHORIZATION);
        let body = match request.body() {
            Some(body) => {
                reqwest::Body::from(body.as_bytes().ok_or(Failure::Unavailable)?.to_vec())
            }
            None => reqwest::Body::default(),
        };
        let outgoing = outgoing.body(body).map_err(|_| Failure::Unavailable)?;
        let reply = self
            .proxied
            .request(outgoing)
            .await
            .map_err(proxy_failure)?;
        // Only status/headers/body are consumed on these bounded MCP paths;
        // reqwest's synthesized response URL never confers destination authority.
        Ok(Response::from(reply.map(reqwest::Body::wrap)))
    }
}

fn proxy_failure(error: hyper_util::client::legacy::Error) -> Failure {
    if chain_has(&error, PublicDnsFailure::NonPublic) {
        return Failure::NonPublic;
    }
    if chain_has(&error, PublicDnsFailure::Lookup) {
        return Failure::Dns;
    }
    let mut node: Option<&(dyn Error + 'static)> = Some(&error);
    while let Some(error) = node {
        if let Some(error) = error.downcast_ref::<ProxyError>() {
            return match error {
                ProxyError::Unsupported => Failure::UnsupportedProxy,
                ProxyError::Timeout => Failure::Timeout,
                ProxyError::Hop => Failure::Proxy,
            };
        }
        node = error.source();
    }
    if error.is_connect() {
        Failure::Unavailable
    } else {
        Failure::Proxy
    }
}

#[derive(Clone, Copy, Debug)]
enum ProxyError {
    Unsupported,
    Timeout,
    Hop,
}
impl std::fmt::Display for ProxyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("guarded MCP connection unavailable")
    }
}
impl Error for ProxyError {}

#[derive(Clone)]
struct PinnedConnector {
    proxy: Arc<ProxySelection>,
    upstream: HttpsConnector<HttpConnector>,
    #[cfg(test)]
    fixture_dns: Option<(&'static str, std::net::IpAddr)>,
}

impl Service<Uri> for PinnedConnector {
    type Response = ProxyIo;
    type Error = ErrorBox;
    type Future = Pin<Box<dyn Future<Output = Result<ProxyIo, ErrorBox>> + Send>>;

    fn poll_ready(&mut self, _: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
        Poll::Ready(Ok(()))
    }

    fn call(&mut self, original: Uri) -> Self::Future {
        let proxy = self.proxy.match_url(&original);
        let upstream = self.upstream.clone();
        #[cfg(test)]
        let fixture_dns = self.fixture_dns;
        Box::pin(async move {
            tokio::time::timeout(CONNECT_TIMEOUT, async move {
                let proxy = proxy.ok_or(ProxyError::Unsupported)?;
                let url = strict_endpoint(&original.to_string())
                    .map_err(|_| PublicDnsFailure::NonPublic)?;
                let authority = match proxy.uri().scheme_str() {
                    Some("http" | "https" | "socks5" | "socks5h") if official_notion(&url) => {
                        original.clone()
                    }
                    // Only tests use an isolated, exact DNS fixture. Its answer
                    // is subjected to the same public-address admission.
                    #[cfg(test)]
                    _ if fixture_dns.is_some_and(|(host, _)| url.host_str() == Some(host)) => {
                        let verified =
                            super::oauth::checked_public_addresses(vec![SocketAddr::new(
                                fixture_dns.unwrap().1,
                                0,
                            )])?;
                        destination(&url, verified[0].ip())?
                    }
                    _ => numeric_destination(&url).await?,
                };
                match proxy.uri().scheme_str() {
                    Some("http" | "https") => {
                        let mut tunnel = Tunnel::new(proxy.uri().clone(), upstream);
                        if let Some(auth) = proxy.basic_auth() {
                            tunnel = tunnel.with_auth(auth.clone());
                        }
                        tunnel
                            .call(authority)
                            .await
                            .map_err(|_| ProxyError::Hop.into())
                    }
                    Some("socks5" | "socks5h") => {
                        let proxy_authority =
                            proxy.uri().authority().ok_or(ProxyError::Unsupported)?;
                        let hop = format!(
                            "http://{}:{}/",
                            proxy_authority.host(),
                            proxy_authority.port_u16().unwrap_or(1080)
                        )
                        .parse::<Uri>()?;
                        let mut tunnel = SocksV5::new(hop, upstream);
                        if let Some((user, pass)) = proxy.raw_auth() {
                            tunnel = tunnel.with_auth(user.to_owned(), pass.to_owned());
                        }
                        tunnel
                            .call(authority)
                            .await
                            .map_err(|_| ProxyError::Hop.into())
                    }
                    _ => Err(ProxyError::Unsupported.into()),
                }
            })
            .await
            .map_err(|_| ProxyError::Timeout)?
        })
    }
}

async fn numeric_destination(url: &Url) -> Result<Uri, ErrorBox> {
    let ip = match url.host().ok_or(PublicDnsFailure::NonPublic)? {
        url::Host::Ipv4(ip) => ip.into(),
        url::Host::Ipv6(ip) => ip.into(),
        url::Host::Domain(host) => {
            let verified = resolve_public(host).await?;
            verified
                .iter()
                .find(|addr| addr.is_ipv4())
                .or(verified.first())
                .ok_or(PublicDnsFailure::Lookup)?
                .ip()
        }
    };
    destination(url, ip)
}

fn destination(url: &Url, ip: std::net::IpAddr) -> Result<Uri, ErrorBox> {
    let port = url.port_or_known_default().ok_or(ProxyError::Unsupported)?;
    // SocketAddr formats bracketed IPv6 safely; the scheme remains HTTPS so
    // Tunnel/SOCKS cannot guess a different port for their authority.
    format!("https://{}/", SocketAddr::new(ip, port))
        .parse()
        .map_err(|_| io::Error::other("invalid guarded destination").into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use hyper_util::client::proxy::matcher::Matcher;
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::TcpListener,
    };

    async fn proxy_header(stream: &mut TcpStream) -> String {
        let mut bytes = Vec::new();
        while bytes.len() < 4096 && !bytes.ends_with(b"\r\n\r\n") {
            bytes.push(stream.read_u8().await.unwrap());
        }
        String::from_utf8(bytes).unwrap()
    }

    fn proxy_matcher(hop: SocketAddr) -> ProxySelection {
        ProxySelection::OS(Matcher::builder().https(format!("http://{hop}")).build())
    }

    #[tokio::test]
    async fn pinned_proxy_uses_numeric_connect_but_keeps_tls_origin_sni() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let hop = listener.local_addr().unwrap();
        let connector = PinnedConnector {
            proxy: Arc::new(proxy_matcher(hop)),
            upstream: HttpsConnectorBuilder::new()
                .try_with_platform_verifier()
                .unwrap()
                .https_or_http()
                .enable_http1()
                .build(),
            fixture_dns: Some(("public-fixture.example", "93.184.216.34".parse().unwrap())),
        };
        let mut outer = HttpsConnectorBuilder::new()
            .try_with_platform_verifier()
            .unwrap()
            .https_only()
            .enable_http1()
            .wrap_connector(connector);
        let fixture = async {
            let (mut connection, _) = listener.accept().await.unwrap();
            assert!(
                proxy_header(&mut connection)
                    .await
                    .starts_with("CONNECT 93.184.216.34:443 HTTP/1.1")
            );
            connection
                .write_all(b"HTTP/1.1 200 Connection established\r\n\r\n")
                .await
                .unwrap();
            let mut acceptor = rustls::server::Acceptor::default();
            let mut buffer = [0; 4096];
            loop {
                let n = connection.read(&mut buffer).await.unwrap();
                assert!(n > 0);
                let mut content = &buffer[..n];
                while !content.is_empty() {
                    acceptor.read_tls(&mut content).unwrap();
                }
                if let Some(hello) = acceptor.accept().map_err(|(error, _)| error).unwrap() {
                    assert_eq!(
                        hello.client_hello().server_name(),
                        Some("public-fixture.example")
                    );
                    break;
                }
            }
            // No certificate/token/user HTTP data. Deliberately fail the TLS
            // connection after seeing SNI; never call any Internet host.
        };
        let (request, ()) = tokio::time::timeout(Duration::from_secs(4), async {
            tokio::join!(
                outer.call(Uri::from_static("https://public-fixture.example/mcp")),
                fixture
            )
        })
        .await
        .unwrap();
        assert!(request.is_err());
    }

    #[tokio::test]
    async fn official_notion_uses_domain_connect_on_http_and_socks_routes() {
        for scheme in ["http", "socks5", "socks5h"] {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let hop = listener.local_addr().unwrap();
            let mut connector = PinnedConnector {
                proxy: Arc::new(ProxySelection::OS(
                    Matcher::builder()
                        .https(format!("{scheme}://{hop}"))
                        .build(),
                )),
                upstream: HttpsConnectorBuilder::new()
                    .try_with_platform_verifier()
                    .unwrap()
                    .https_or_http()
                    .enable_http1()
                    .build(),
                // Even when local DNS would be Fake-IP, this exact compiled
                // origin uses the configured proxy's resolver. Dynamic origins
                // are still checked by the separate rejection fixture below.
                fixture_dns: Some(("mcp.notion.com", "198.18.0.12".parse().unwrap())),
            };
            let fixture = async {
                let (mut stream, _) = listener.accept().await.unwrap();
                if scheme == "http" {
                    assert!(
                        proxy_header(&mut stream)
                            .await
                            .starts_with("CONNECT mcp.notion.com:443 HTTP/1.1")
                    );
                    stream
                        .write_all(b"HTTP/1.1 200 Connection established\r\n\r\n")
                        .await
                        .unwrap();
                } else {
                    let mut greeting = [0; 3];
                    stream.read_exact(&mut greeting).await.unwrap();
                    assert_eq!(greeting, [5, 1, 0]);
                    stream.write_all(&[5, 0]).await.unwrap();
                    let mut header = [0; 5];
                    stream.read_exact(&mut header).await.unwrap();
                    assert_eq!(&header[..4], &[5, 1, 0, 3]);
                    let mut domain = vec![0; header[4] as usize];
                    stream.read_exact(&mut domain).await.unwrap();
                    assert_eq!(domain, b"mcp.notion.com");
                    assert_eq!(stream.read_u16().await.unwrap(), 443);
                    stream
                        .write_all(&[5, 0, 0, 1, 127, 0, 0, 1, 0, 0])
                        .await
                        .unwrap();
                }
            };
            let (result, ()) = tokio::time::timeout(Duration::from_secs(4), async {
                tokio::join!(
                    connector.call(Uri::from_static("https://mcp.notion.com/mcp")),
                    fixture
                )
            })
            .await
            .unwrap();
            assert!(result.is_ok(), "{scheme}");
        }
    }

    #[tokio::test]
    async fn protected_mcp_rejects_fake_dns_before_talking_to_proxy() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let hop = listener.local_addr().unwrap();
        let mut connector = PinnedConnector {
            proxy: Arc::new(proxy_matcher(hop)),
            upstream: HttpsConnectorBuilder::new()
                .try_with_platform_verifier()
                .unwrap()
                .https_or_http()
                .enable_http1()
                .build(),
            fixture_dns: Some(("public-fixture.example", "198.18.0.12".parse().unwrap())),
        };
        let Err(error) = connector
            .call(Uri::from_static("https://public-fixture.example/mcp"))
            .await
        else {
            panic!("private/fake answer was accepted")
        };
        assert!(chain_has(error.as_ref(), PublicDnsFailure::NonPublic));
        assert!(
            tokio::time::timeout(Duration::from_millis(30), listener.accept())
                .await
                .is_err()
        );
    }

    #[tokio::test]
    async fn guarded_transport_stops_at_failed_proxy_and_reports_local_code() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let hop = listener.local_addr().unwrap();
        let direct = Client::builder().no_proxy().build().unwrap();
        let client = WireClient::Public(Arc::new(
            PublicClient::new(direct, proxy_matcher(hop)).unwrap(),
        ));
        let url = Url::parse("https://93.184.216.34/mcp").unwrap();
        let request = client.request(reqwest::Method::POST, url).body("synthetic");
        let fixture = async {
            let (mut connection, _) = listener.accept().await.unwrap();
            let header = proxy_header(&mut connection).await;
            assert!(header.starts_with("CONNECT 93.184.216.34:443 HTTP/1.1"));
            assert!(!header.contains("synthetic"));
            connection
                .write_all(b"HTTP/1.1 502 Proxy unavailable\r\nContent-Length: 0\r\n\r\n")
                .await
                .unwrap();
        };
        let (result, ()) = tokio::time::timeout(Duration::from_secs(4), async {
            tokio::join!(client.send(request), fixture)
        })
        .await
        .unwrap();
        assert_eq!(result.unwrap_err(), Failure::Proxy);
        assert!(
            tokio::time::timeout(Duration::from_millis(30), listener.accept())
                .await
                .is_err()
        );
    }

    #[test]
    fn only_exact_official_notion_origin_can_delegate_its_dns() {
        let yes = |s: &str| official_notion(&Url::parse(s).unwrap());
        assert!(yes("https://mcp.notion.com/mcp"));
        for url in [
            "https://mcp.notion.com.evil.example/mcp",
            "https://mcp.notion.com:444/mcp",
            "http://mcp.notion.com/mcp",
        ] {
            assert!(!yes(url), "{url}");
        }
    }
}
