//! The host's configured proxy is the trusted egress for guarded HTTPS.
//! On that route the proxy resolves the validated origin hostname. Clew
//! retains direct DNS validation when no proxy applies, and validates TLS
//! against the original destination on both routes.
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
    pin::Pin,
    sync::Arc,
    task::{Context, Poll},
    time::Duration,
};
use tokio::net::TcpStream;
use tower_service::Service;

use super::oauth::{FakeIpScope, PublicDnsFailure, strict_endpoint};

pub(super) const CONNECT_TIMEOUT: Duration = Duration::from_secs(6);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Failure {
    Dns,
    NonPublic,
    UnsupportedProxy,
    Proxy,
    ProxyResponse,
    Connect,
    ConnectTimeout,
    Timeout,
    Unavailable,
}

impl Failure {
    fn reqwest(error: reqwest::Error) -> Self {
        if error.is_timeout() {
            return if error.is_connect() {
                Self::ConnectTimeout
            } else {
                Self::Timeout
            };
        }
        if chain_has(&error, PublicDnsFailure::NonPublic) {
            return Self::NonPublic;
        }
        if chain_has(&error, PublicDnsFailure::Lookup) {
            return Self::Dns;
        }
        if error.is_connect() {
            Self::Connect
        } else {
            Self::Unavailable
        }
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
    Ordinary(Client),
    Public(Arc<PublicClient>),
}

impl From<Client> for WireClient {
    fn from(client: Client) -> Self {
        Self::Ordinary(client)
    }
}

impl WireClient {
    pub(super) fn request(&self, method: reqwest::Method, url: Url) -> RequestBuilder {
        self.inner().request(method, url)
    }

    fn inner(&self) -> &Client {
        match self {
            Self::Public(http) => &http.direct,
            Self::Ordinary(client) => client,
        }
    }

    pub(super) fn public(
        direct: Client,
        scoped: Option<(FakeIpScope, Client)>,
    ) -> Result<Self, Failure> {
        Ok(Self::Public(Arc::new(PublicClient::new(
            direct,
            scoped,
            ProxySelection::current(),
        )?)))
    }

    #[cfg(test)]
    pub(super) fn public_for_tests(direct: Client, routes: ProxySelection) -> Self {
        Self::Public(Arc::new(PublicClient::new(direct, None, routes).unwrap()))
    }

    pub(super) async fn send(&self, request: RequestBuilder) -> Result<Response, Failure> {
        let request = request.build().map_err(Failure::reqwest)?;
        match self {
            Self::Public(client) => client.execute(request).await,
            Self::Ordinary(client) => client.execute(request).await.map_err(Failure::reqwest),
        }
    }

    pub(super) fn has_configured_proxy_for(&self, url: &Url) -> bool {
        matches!(self, Self::Public(http) if url.as_str().parse().is_ok_and(|uri| http.proxy.match_url(&uri).is_some()))
    }

    pub(super) fn allows_fake_ip(&self, url: &Url) -> bool {
        matches!(self, Self::Public(http) if http.scoped_client(url).is_some())
    }
}

type ProxyIo = MaybeHttpsStream<TokioIo<TcpStream>>;
type ErrorBox = Box<dyn Error + Send + Sync>;
type ProxyClient = HyperClient<HttpsConnector<ProxyConnector>, reqwest::Body>;

pub(super) struct PublicClient {
    direct: Client,
    scoped: Option<(FakeIpScope, Client)>,
    proxy: Arc<ProxySelection>,
    proxied: ProxyClient,
}

impl PublicClient {
    fn new(
        direct: Client,
        scoped: Option<(FakeIpScope, Client)>,
        proxy: ProxySelection,
    ) -> Result<Self, Failure> {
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
            .wrap_connector(ProxyConnector {
                proxy: proxy.clone(),
                upstream,
            });
        let proxied = HyperClient::builder(TokioExecutor::new())
            .retry_canceled_requests(false)
            .build(connector);
        Ok(Self {
            direct,
            scoped,
            proxy,
            proxied,
        })
    }

    fn scoped_client(&self, url: &Url) -> Option<&Client> {
        let (scope, client) = self.scoped.as_ref()?;
        scope.accepts(url).then_some(client)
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
            let direct = self.scoped_client(request.url()).unwrap_or(&self.direct);
            return direct.execute(request).await.map_err(Failure::reqwest);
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
    let mut node: Option<&(dyn Error + 'static)> = Some(&error);
    while let Some(error) = node {
        if let Some(error) = error.downcast_ref::<ProxyError>() {
            return match error {
                ProxyError::Unsupported => Failure::UnsupportedProxy,
                ProxyError::Timeout => Failure::ConnectTimeout,
                ProxyError::Hop => Failure::Proxy,
            };
        }
        node = error.source();
    }
    if error.is_connect() {
        Failure::Connect
    } else {
        Failure::ProxyResponse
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
struct ProxyConnector {
    proxy: Arc<ProxySelection>,
    upstream: HttpsConnector<HttpConnector>,
}

impl Service<Uri> for ProxyConnector {
    type Response = ProxyIo;
    type Error = ErrorBox;
    type Future = Pin<Box<dyn Future<Output = Result<ProxyIo, ErrorBox>> + Send>>;

    fn poll_ready(&mut self, _: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
        Poll::Ready(Ok(()))
    }

    fn call(&mut self, original: Uri) -> Self::Future {
        let proxy = self.proxy.match_url(&original);
        let upstream = self.upstream.clone();
        Box::pin(async move {
            tokio::time::timeout(CONNECT_TIMEOUT, async move {
                strict_endpoint(&original.to_string()).map_err(|_| PublicDnsFailure::NonPublic)?;
                let proxy = proxy.ok_or(ProxyError::Unsupported)?;
                // Keep the exact origin authority for CONNECT/SOCKS and let
                // the configured hop do DNS. The enclosing TLS connector
                // independently checks the origin's certificate and SNI.
                match proxy.uri().scheme_str() {
                    Some("http" | "https") => {
                        let mut tunnel = Tunnel::new(proxy.uri().clone(), upstream);
                        if let Some(auth) = proxy.basic_auth() {
                            tunnel = tunnel.with_auth(auth.clone());
                        }
                        tunnel
                            .call(original)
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
                            .call(original)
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

#[cfg(test)]
#[path = "http_route_fixture.rs"]
pub(super) mod fixture;

#[cfg(test)]
mod tests {
    use super::*;
    use hyper_util::client::proxy::matcher::Matcher;
    use std::net::SocketAddr;
    use std::sync::atomic::{AtomicUsize, Ordering};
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

    fn proxy_matcher(scheme: &str, hop: SocketAddr) -> ProxySelection {
        ProxySelection::OS(
            Matcher::builder()
                .https(format!("{scheme}://{hop}"))
                .build(),
        )
    }

    fn direct_client() -> Client {
        Client::builder().no_proxy().build().unwrap()
    }

    #[tokio::test]
    async fn guarded_http_proxy_connect_preserves_destination_hostname_and_tls_sni() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let client = WireClient::public_for_tests(
            direct_client(),
            proxy_matcher("http", listener.local_addr().unwrap()),
        );
        let url = Url::parse("https://origin.fixture.invalid:9443/mcp?test=content").unwrap();
        let request = client
            .request(reqwest::Method::POST, url)
            .bearer_auth("fixture-origin-token")
            .body("fixture-origin-body");
        let peer = async {
            let (mut connection, _) = listener.accept().await.unwrap();
            let header = proxy_header(&mut connection).await;
            assert!(header.starts_with("CONNECT origin.fixture.invalid:9443 HTTP/1.1"));
            assert!(!header.contains("fixture-origin") && !header.contains("test=content"));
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
                        Some("origin.fixture.invalid")
                    );
                    break;
                }
            }
            // No origin certificate: do not complete TLS or send an HTTP request.
        };
        let (result, ()) = tokio::time::timeout(Duration::from_secs(4), async {
            tokio::join!(client.send(request), peer)
        })
        .await
        .unwrap();
        assert!(result.is_err());
    }

    #[tokio::test]
    async fn configured_https_proxy_starts_tls_before_connect() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let client = WireClient::public_for_tests(
            direct_client(),
            proxy_matcher("https", listener.local_addr().unwrap()),
        );
        let request = client.request(
            reqwest::Method::POST,
            Url::parse("https://origin.fixture.invalid/mcp").unwrap(),
        );
        let peer = async {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut record = [0; 5];
            stream.read_exact(&mut record).await.unwrap();
            assert_eq!(record[0], 0x16, "HTTPS hop begins with a TLS handshake");
            assert_eq!(record[1], 3);
            // Refuse the hop before TLS finishes. No certificate exception,
            // plaintext CONNECT, provider request or credential exchange.
        };
        let (result, ()) = tokio::time::timeout(Duration::from_secs(4), async {
            tokio::join!(client.send(request), peer)
        })
        .await
        .unwrap();
        assert_eq!(result.unwrap_err(), Failure::Proxy);
    }

    #[tokio::test]
    async fn both_socks_routes_send_hostname_to_configured_proxy() {
        for scheme in ["socks5", "socks5h"] {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let mut connector = ProxyConnector {
                proxy: Arc::new(proxy_matcher(scheme, listener.local_addr().unwrap())),
                upstream: HttpsConnectorBuilder::new()
                    .try_with_platform_verifier()
                    .unwrap()
                    .https_or_http()
                    .enable_http1()
                    .build(),
            };
            let fixture = async {
                let (mut stream, _) = listener.accept().await.unwrap();
                let mut greeting = [0; 3];
                stream.read_exact(&mut greeting).await.unwrap();
                assert_eq!(greeting, [5, 1, 0]);
                stream.write_all(&[5, 0]).await.unwrap();
                let mut header = [0; 5];
                stream.read_exact(&mut header).await.unwrap();
                assert_eq!(&header[..4], &[5, 1, 0, 3]);
                let mut domain = vec![0; header[4] as usize];
                stream.read_exact(&mut domain).await.unwrap();
                assert_eq!(domain, b"service.fixture.invalid");
                assert_eq!(stream.read_u16().await.unwrap(), 443);
                stream
                    .write_all(&[5, 0, 0, 1, 127, 0, 0, 1, 0, 0])
                    .await
                    .unwrap();
            };
            let (result, ()) = tokio::time::timeout(Duration::from_secs(4), async {
                tokio::join!(
                    connector.call(Uri::from_static("https://service.fixture.invalid/mcp")),
                    fixture
                )
            })
            .await
            .unwrap();
            assert!(result.is_ok(), "{scheme}");
        }
    }

    #[tokio::test]
    async fn guarded_url_admission_precedes_dialing_the_configured_proxy() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let client = WireClient::public_for_tests(
            direct_client(),
            proxy_matcher("http", listener.local_addr().unwrap()),
        );
        for url in [
            "http://service.fixture.invalid/mcp",
            "https://localhost./mcp",
            "https://service.local/mcp",
            "https://192.168.1.1/mcp",
            "https://198.19.4.5/mcp",
            "https://[::ffff:169.254.169.254]/mcp",
            "https://fake-user@service.fixture.invalid/mcp",
            "https://service.fixture.invalid/mcp#fragment",
        ] {
            // reqwest normalizes raw URL userinfo into an Authorization header
            // in RequestBuilder. Preserve the literal URL to exercise the final
            // transport check on a raw Request that didn't pass the OAuth gate.
            let request = reqwest::Request::new(reqwest::Method::GET, Url::parse(url).unwrap());
            let WireClient::Public(public) = &client else {
                unreachable!()
            };
            assert_eq!(
                public.execute(request).await.unwrap_err(),
                Failure::NonPublic,
                "{url}"
            );
        }
        assert!(
            tokio::time::timeout(Duration::from_millis(30), listener.accept())
                .await
                .is_err()
        );
    }

    fn counting_dns_client(calls: Arc<AtomicUsize>) -> Client {
        use reqwest::dns::{Name, Resolve, Resolving};
        struct DirectDns(Arc<AtomicUsize>);
        impl Resolve for DirectDns {
            fn resolve(&self, _: Name) -> Resolving {
                self.0.fetch_add(1, Ordering::SeqCst);
                Box::pin(async { Err(std::io::Error::other("direct route was used").into()) })
            }
        }
        Client::builder()
            .no_proxy()
            .dns_resolver(Arc::new(DirectDns(calls)))
            .build()
            .unwrap()
    }

    #[tokio::test]
    async fn proxy_bypass_selects_the_scoped_pool_only_for_its_https_origin() {
        let strict = Arc::new(AtomicUsize::new(0));
        let scoped = Arc::new(AtomicUsize::new(0));
        let routes = ProxySelection::OS(
            Matcher::builder()
                .https("http://127.0.0.1:9")
                .no("github.com,example.org")
                .build(),
        );
        let client = PublicClient::new(
            counting_dns_client(strict.clone()),
            Some((
                FakeIpScope::GithubDevice,
                counting_dns_client(scoped.clone()),
            )),
            routes,
        )
        .unwrap();
        for target in [
            "https://github.com/login/device/code",
            "https://github.com:8443/token",
            "https://example.org/token",
        ] {
            let request = reqwest::Request::new(reqwest::Method::GET, Url::parse(target).unwrap());
            assert!(client.execute(request).await.is_err());
        }
        assert_eq!(scoped.load(Ordering::SeqCst), 1);
        assert_eq!(strict.load(Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn guarded_transport_stops_at_failed_proxy_without_dialing_direct() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let direct_dns = Arc::new(AtomicUsize::new(0));
        let direct = counting_dns_client(direct_dns.clone());
        let client = WireClient::public_for_tests(
            direct,
            proxy_matcher("http", listener.local_addr().unwrap()),
        );
        let url = Url::parse("https://service.fixture.invalid/mcp").unwrap();
        let request = client.request(reqwest::Method::POST, url).body("synthetic");
        let fixture = async {
            let (mut connection, _) = listener.accept().await.unwrap();
            let header = proxy_header(&mut connection).await;
            assert!(header.starts_with("CONNECT service.fixture.invalid:443 HTTP/1.1"));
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
        assert_eq!(direct_dns.load(Ordering::SeqCst), 0);
        assert!(
            tokio::time::timeout(Duration::from_millis(30), listener.accept())
                .await
                .is_err()
        );
    }
}
