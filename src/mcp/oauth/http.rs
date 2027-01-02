//! OAuth retains URL and credential admission while using the standard host network.

use super::OAuthError;
use crate::mcp::http_route::{CONNECT_TIMEOUT, Failure, WireClient};
use futures::TryStreamExt;
use reqwest::{Method, Response};
use tracing::instrument::WithSubscriber;
use url::Url;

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
    crate::http_client_builder()
        .no_redirects()
        .no_retries()
        .connect_timeout(CONNECT_TIMEOUT)
        .build()
        .map(WireClient::from)
        .map_err(|_| OAuthError::DiscoveryUnavailable)
}

/// Catalog URLs keep the caller's query through the guarded HTTPS route,
/// without an OAuth header. Readonly HTTPS redirects are bounded; issuer validation is unchanged.
pub(crate) fn public_metadata_url(raw: &str) -> Option<Url> {
    public_https_endpoint(parse_endpoint_with_fragment(raw).ok()?).ok()
}

fn catalog_client_builder() -> crate::http_client::HttpClientBuilder {
    crate::http_client_builder()
        .catalog_redirects()
        .no_retries()
        .connect_timeout(CONNECT_TIMEOUT)
        .timeout(std::time::Duration::from_secs(10))
}

pub(crate) async fn fetch_public_metadata(raw: &str) -> Result<Response, OAuthError> {
    let client = catalog_client_builder()
        .build()
        .map_err(|_| OAuthError::DiscoveryUnavailable)?;
    fetch_metadata_with(&client, raw).await
}

async fn fetch_metadata_with(
    client: &crate::http_client::HttpClient,
    raw: &str,
) -> Result<Response, OAuthError> {
    let mut url = public_metadata_url(raw).ok_or(OAuthError::PolicyDenied)?;
    // Fragments are client-only; signed queries retain their original semantics.
    url.set_fragment(None);
    client
        .send(client.get(url))
        .with_subscriber(quiet())
        .await
        .map_err(|error| http_failure(Failure::transport(error)))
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
    pub(super) fn for_tests(client: impl Into<WireClient>) -> Self {
        Self {
            client: client.into(),
            allow_fixture_loopback: true,
        }
    }

    /// Finish asynchronous host route selection before the grant is claimed.
    pub(super) async fn pin_token(&self, url: &Url) -> Result<Self, OAuthError> {
        let url = self.endpoint(url.as_str())?;
        let client = self
            .client
            .pin_no_redirect(&url)
            .with_subscriber(quiet())
            .await
            .map_err(http_failure)?;
        Ok(Self {
            client,
            #[cfg(test)]
            allow_fixture_loopback: self.allow_fixture_loopback,
        })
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
        // A transient HTTP failure is not a definitive rejection, even when
        // its body resembles an OAuth invalid_grant response.
        if rotating
            && (response.status().is_server_error()
                || matches!(response.status().as_u16(), 408 | 429))
        {
            return Err(OAuthError::RefreshUnconfirmed);
        }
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
        Failure::Proxy | Failure::Connect | Failure::ConnectTimeout => http_failure(error),
        _ => OAuthError::RefreshUnconfirmed,
    }
}

fn http_failure(error: Failure) -> OAuthError {
    match error {
        Failure::Proxy => OAuthError::NetworkProxy,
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
    let url = parse_endpoint(raw)?;
    if url.scheme() == "https" || (url.scheme() == "http" && loopback(&url)) {
        Ok(url)
    } else {
        Err(OAuthError::PolicyDenied)
    }
}

fn loopback(url: &Url) -> bool {
    match url.host() {
        Some(url::Host::Domain(host)) => host.eq_ignore_ascii_case("localhost"),
        Some(url::Host::Ipv4(ip)) => ip.is_loopback(),
        Some(url::Host::Ipv6(ip)) => ip.is_loopback(),
        None => false,
    }
}

fn public_https_endpoint(url: Url) -> Result<Url, OAuthError> {
    if url.scheme() != "https" {
        return Err(OAuthError::PolicyDenied);
    }
    Ok(url)
}

pub(super) fn strict_issuer(raw: &str) -> Result<Url, OAuthError> {
    let url = strict_endpoint(raw)?;
    if url.query().is_some() {
        return Err(OAuthError::InvalidConfiguration);
    }
    Ok(url)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rotation_distinguishes_pre_dispatch_failures_from_uncertain_delivery() {
        for failure in [Failure::Timeout, Failure::Unavailable] {
            assert_eq!(rotation_failure(failure), OAuthError::RefreshUnconfirmed);
        }
        for failure in [Failure::Connect, Failure::ConnectTimeout, Failure::Proxy] {
            assert_eq!(rotation_failure(failure), http_failure(failure));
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
        use tokio::{
            io::{AsyncReadExt, AsyncWriteExt},
            net::TcpListener,
        };

        let proxy = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = proxy.local_addr().unwrap();
        let oauth = Http {
            client: proxy_fixture(address),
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
            let oauth = Http {
                client: proxy_fixture(address),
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

    fn proxy_fixture(address: std::net::SocketAddr) -> WireClient {
        crate::http_client_builder()
            .proxy_for_tests(format!("http://{address}").parse().unwrap())
            .no_redirects()
            .no_retries()
            .build()
            .unwrap()
            .into()
    }

    #[tokio::test]
    async fn host_https_admission_does_not_guess_dns_or_address_scope() {
        let http = Http::new().unwrap();
        for raw in [
            "http://localhost/",
            "http://127.0.0.1/",
            "http://[::1]/",
            "https://localhost/",
            "https://printer.local/",
            "https://10.0.0.1/",
            "https://198.18.0.1/",
            "https://[fc00::1]/",
            "https://login.fixture.invalid/",
        ] {
            let url = strict_endpoint(raw).unwrap();
            assert!(http.check_browser_endpoint(&url).await.is_ok());
        }
        for raw in [
            "http://host/",
            "https://@host/",
            "https://user:pass@host/",
            "https://host:0/",
            "https://host/#fragment",
            "https://host\\other/",
        ] {
            assert!(strict_endpoint(raw).is_err(), "{raw}");
        }
        assert!(strict_issuer("https://host/?query=1").is_err());
    }
    fn catalog_fixture(
        responses: Vec<String>,
    ) -> (
        crate::http_client::HttpClient,
        std::thread::JoinHandle<Vec<String>>,
    ) {
        let (proxy, worker) = crate::mcp::http_route::fixture::tls_redirects(responses);
        let ca = reqwest::Certificate::from_der(include_bytes!(
            "../../../tests/fixtures/mcp-proxy-tls/ca.der"
        ))
        .unwrap();
        let client = catalog_client_builder()
            .proxy_for_tests(proxy)
            .add_root_certificate(ca)
            .build()
            .unwrap();
        (client, worker)
    }

    fn redirect(location: &str) -> String {
        format!(
            "HTTP/1.1 302 Found\r\nLocation: {location}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
        )
    }

    fn catalog_ok() -> String {
        "HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}".into()
    }

    #[tokio::test]
    async fn catalog_entry_follows_five_https_hops_and_preserves_signed_query() {
        let mut replies = vec![redirect("/next?sig=a%2Bb&lang=zh&lang=en")];
        replies.extend((2..=5).map(|n| redirect(&format!("https://cdn.fixture.invalid/hop{n}"))));
        replies.push(catalog_ok());
        let (client, worker) = catalog_fixture(replies);
        let response =
            fetch_metadata_with(&client, "https://catalog.fixture.invalid/start?raw=1#local")
                .await
                .unwrap();
        assert_eq!(bytes(response).await.unwrap(), b"{}");
        let requests = worker.join().unwrap();
        assert_eq!(requests.len(), 6);
        assert!(requests[0].starts_with("GET /start?raw=1 HTTP/1.1"));
        assert!(requests[1].starts_with("GET /next?sig=a%2Bb&lang=zh&lang=en HTTP/1.1"));
        assert!(
            requests
                .iter()
                .all(|head| !head.to_ascii_lowercase().contains("authorization:"))
        );
    }

    #[tokio::test]
    async fn catalog_tls_redirect_strips_origin_credentials_before_next_host() {
        let (client, worker) = catalog_fixture(vec![
            redirect("https://cdn.fixture.invalid/next"),
            catalog_ok(),
        ]);
        let response = client
            .send(
                client
                    .get("https://catalog.fixture.invalid/start")
                    .bearer_auth("synthetic-only")
                    .header(reqwest::header::COOKIE, "session=synthetic")
                    .header(reqwest::header::HOST, "catalog.fixture.invalid"),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        let requests = worker.join().unwrap();
        assert_eq!(requests.len(), 2);
        assert!(
            requests[0]
                .to_ascii_lowercase()
                .contains("authorization: bearer synthetic-only")
        );
        let next = requests[1].to_ascii_lowercase();
        assert!(!next.contains("authorization:") && !next.contains("cookie:"));
        assert!(next.contains("host: cdn.fixture.invalid"));
    }

    #[tokio::test]
    async fn catalog_entry_stops_at_sixth_redirect_and_rejects_unsafe_next_hop() {
        let (client, worker) = catalog_fixture(vec![redirect("/again"); 6]);
        assert!(
            fetch_metadata_with(&client, "https://catalog.fixture.invalid/start")
                .await
                .is_err()
        );
        assert_eq!(worker.join().unwrap().len(), 6);
        for location in [
            "http://127.0.0.1:9/private",
            "https://user:secret@cdn.fixture.invalid/private",
            "https://@cdn.fixture.invalid/private",
        ] {
            let (client, worker) = catalog_fixture(vec![redirect(location)]);
            assert!(
                fetch_metadata_with(&client, "https://catalog.fixture.invalid/start")
                    .await
                    .is_err(),
                "{location}"
            );
            assert_eq!(worker.join().unwrap().len(), 1);
        }
    }
}
