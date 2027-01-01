//! Host HTTP transport. Route the actual request once, before selecting a
//! connection pool; a PAC decision can depend on the full target (not only
//! the destination origin used by reqwest's synchronous proxy matcher).
use crate::network_policy::{self, RouteError};
use reqwest::{
    Client, Error, IntoUrl, Method, Request, RequestBuilder, Response, StatusCode, Url,
    header::{self},
};
use std::{
    collections::HashMap,
    fmt,
    sync::{Arc, Mutex},
    time::Duration,
};

#[cfg(windows)]
pub(crate) use network_policy::stdio_system_proxy_env;

pub enum HttpError {
    Reqwest(Error),
    Proxy(Error),
    ProxyAuthentication,
    Route(RouteError),
    Redirect,
    Timeout,
}

impl From<Error> for HttpError {
    fn from(error: Error) -> Self {
        Self::Reqwest(error)
    }
}
impl HttpError {
    pub fn is_timeout(&self) -> bool {
        match self {
            Self::Reqwest(error) | Self::Proxy(error) => error.is_timeout(),
            Self::Route(error) => error.is_timeout(),
            Self::Timeout => true,
            _ => false,
        }
    }
    pub fn is_connect(&self) -> bool {
        match self {
            Self::Reqwest(error) | Self::Proxy(error) => error.is_connect(),
            Self::Route(_) => true, // The request has not reached its transport.
            _ => false,
        }
    }
    pub fn is_request(&self) -> bool {
        matches!(self, Self::Reqwest(error) | Self::Proxy(error) if error.is_request())
            || matches!(self, Self::Redirect)
    }
    pub fn is_builder(&self) -> bool {
        matches!(self, Self::Reqwest(error) | Self::Proxy(error) if error.is_builder())
    }
    pub fn is_proxy(&self) -> bool {
        matches!(
            self,
            Self::Proxy(_) | Self::ProxyAuthentication | Self::Route(_)
        )
    }
}
impl HttpError {
    /// Fixed vocabulary only: underlying messages are inspected, never exposed.
    pub fn classification(&self) -> &'static str {
        if self.is_timeout() {
            return "HTTP request timed out";
        }
        if matches!(self, Self::ProxyAuthentication) {
            return "HTTP proxy authentication failed";
        }
        if matches!(self, Self::Redirect) {
            return "HTTP redirect destination or limit rejected";
        }
        if let Self::Reqwest(error) | Self::Proxy(error) = self {
            use std::error::Error as _;
            let mut cause = error.source();
            while let Some(error) = cause {
                if let Some(io) = error.downcast_ref::<std::io::Error>() {
                    match io.kind() {
                        std::io::ErrorKind::ConnectionRefused => return "HTTP connection refused",
                        std::io::ErrorKind::ConnectionReset
                        | std::io::ErrorKind::ConnectionAborted
                        | std::io::ErrorKind::BrokenPipe => return "HTTP connection reset",
                        std::io::ErrorKind::TimedOut => return "HTTP request timed out",
                        _ => {}
                    }
                }
                let message = error.to_string().to_ascii_lowercase();
                if message.contains("certificate")
                    || message.contains("tls")
                    || message.contains("ssl")
                {
                    return "HTTP TLS/CA validation or handshake failed";
                }
                if message.contains("dns")
                    || message.contains("name resolution")
                    || message.contains("lookup address")
                    || message.contains("no such host")
                {
                    return "HTTP DNS resolution failed";
                }
                if message.contains("proxy authentication") || message.contains("status code 407") {
                    return "HTTP proxy authentication failed";
                }
                cause = error.source();
            }
        }
        if self.is_proxy() {
            "HTTP proxy connection failed"
        } else if self.is_connect() {
            "HTTP connection failed"
        } else {
            "HTTP request failed"
        }
    }
}

impl fmt::Display for HttpError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // A provider URL, query, request body or proxy credential must never
        // become a diagnostic through the underlying library's error text.
        if let Self::Route(error) = self {
            return write!(f, "{error}");
        }
        f.write_str(self.classification())
    }
}
impl fmt::Debug for HttpError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}
impl std::error::Error for HttpError {}

#[derive(Clone, Copy)]
enum Redirects {
    None,
    Ordinary,
    Catalog,
}

#[cfg(test)]
type TestRoute = Arc<
    dyn Fn(Url) -> futures::future::BoxFuture<'static, Result<Option<Url>, RouteError>>
        + Send
        + Sync,
>;

#[derive(Clone)]
pub struct HttpClientBuilder {
    connect: Option<Duration>,
    read: Option<Duration>,
    timeout: Option<Duration>,
    direct: bool,
    retry: bool,
    redirects: Redirects,
    https_only: bool,
    user_agent: Option<String>,
    #[cfg(test)]
    test_route: Option<TestRoute>,
    #[cfg(test)]
    root_certificates: Vec<reqwest::Certificate>,
}

pub fn http_client_builder() -> HttpClientBuilder {
    HttpClientBuilder {
        connect: None,
        read: None,
        timeout: None,
        direct: false,
        retry: true,
        redirects: Redirects::Ordinary,
        https_only: false,
        user_agent: None,
        #[cfg(test)]
        test_route: None,
        #[cfg(test)]
        root_certificates: Vec::new(),
    }
}

impl HttpClientBuilder {
    pub fn connect_timeout(mut self, value: Duration) -> Self {
        self.connect = Some(value);
        self
    }
    pub fn read_timeout(mut self, value: Duration) -> Self {
        self.read = Some(value);
        self
    }
    pub fn timeout(mut self, value: Duration) -> Self {
        self.timeout = Some(value);
        self
    }
    pub fn no_proxy(mut self) -> Self {
        self.direct = true;
        self
    }
    pub fn no_redirects(mut self) -> Self {
        self.redirects = Redirects::None;
        self
    }
    pub fn catalog_redirects(mut self) -> Self {
        self.https_only = true;
        self.redirects = Redirects::Catalog;
        self
    }
    pub fn no_retries(mut self) -> Self {
        self.retry = false;
        self
    }
    pub fn https_only(mut self, value: bool) -> Self {
        self.https_only = value;
        self
    }
    pub fn user_agent(mut self, value: impl Into<String>) -> Self {
        self.user_agent = Some(value.into());
        self
    }
    #[cfg(test)]
    pub(crate) fn proxy_for_tests(self, mut proxy: Url) -> Self {
        if matches!(proxy.scheme(), "socks" | "socks5") {
            proxy.set_scheme("socks5h").unwrap();
        }
        self.route_for_tests(move |target| {
            let route = (!network_policy::is_loopback_url(&target)).then(|| proxy.clone());
            async move { Ok(route) }
        })
    }
    #[cfg(test)]
    pub(crate) fn route_for_tests<F, Fut>(mut self, select: F) -> Self
    where
        F: Fn(Url) -> Fut + Send + Sync + 'static,
        Fut: std::future::Future<Output = Result<Option<Url>, RouteError>> + Send + 'static,
    {
        self.test_route = Some(Arc::new(move |target| Box::pin(select(target))));
        self
    }
    #[cfg(test)]
    pub(crate) fn add_root_certificate(mut self, cert: reqwest::Certificate) -> Self {
        self.root_certificates.push(cert);
        self
    }
    fn make_client(&self, route: Option<&Url>) -> Result<Client, Error> {
        let mut builder = Client::builder()
            .no_proxy()
            // Only the route layer follows redirects, so every next target is
            // resolved before it may acquire a connection.
            .redirect(reqwest::redirect::Policy::none())
            .https_only(self.https_only);
        if let Some(proxy) = route {
            builder = builder.proxy(reqwest::Proxy::all(proxy.clone())?);
        }
        if let Some(value) = self.connect {
            builder = builder.connect_timeout(value);
        }
        if let Some(value) = self.read {
            builder = builder.read_timeout(value);
        }
        if let Some(value) = self.timeout {
            builder = builder.timeout(value);
        }
        if !self.retry {
            builder = builder.retry(reqwest::retry::never());
        }
        if let Some(value) = &self.user_agent {
            builder = builder.user_agent(value);
        }
        #[cfg(test)]
        if !self.root_certificates.is_empty() {
            builder = builder.tls_certs_only(self.root_certificates.clone());
        }
        builder.build()
    }
    pub fn build(self) -> Result<HttpClient, Error> {
        let direct = self.make_client(None)?;
        Ok(HttpClient {
            direct,
            routing: Some(Arc::new(Routing {
                policy: self,
                pools: Mutex::new(HashMap::new()),
            })),
            pinned: None,
        })
    }
}

struct Routing {
    policy: HttpClientBuilder,
    // The key is the actual route, not the target origin. A change of route
    // can never reuse another proxy's connection pool. Builder settings are
    // fixed for this consumer; independent consumers keep their own limits.
    pools: Mutex<HashMap<Url, Client>>,
}

#[derive(Clone)]
pub struct HttpClient {
    direct: Client,
    routing: Option<Arc<Routing>>,
    pinned: Option<(Url, bool)>,
}

/// Explicitly supplied clients are only used for existing injected fixture
/// transports. Production clients are created through http_client_builder.
impl From<Client> for HttpClient {
    fn from(direct: Client) -> Self {
        Self {
            direct,
            routing: None,
            pinned: None,
        }
    }
}

impl HttpClient {
    pub fn request(&self, method: Method, url: impl IntoUrl) -> RequestBuilder {
        self.direct.request(method, url)
    }
    pub fn get(&self, url: impl IntoUrl) -> RequestBuilder {
        self.request(Method::GET, url)
    }
    pub fn post(&self, url: impl IntoUrl) -> RequestBuilder {
        self.request(Method::POST, url)
    }
    pub fn delete(&self, url: impl IntoUrl) -> RequestBuilder {
        self.request(Method::DELETE, url)
    }
    pub async fn send(&self, builder: RequestBuilder) -> Result<Response, HttpError> {
        self.execute(builder.build()?).await
    }
    /// Complete route preparation before a caller claims an irreversible or
    /// rotating exchange. The returned client can send only the pinned target
    /// on this selected connection pool; no late proxy lookup or redirect.
    pub(crate) async fn pin_no_redirect(&self, url: &Url) -> Result<Self, HttpError> {
        if let Some((target, _)) = &self.pinned {
            return if target == url {
                Ok(self.clone())
            } else {
                Err(HttpError::Redirect)
            };
        }
        let (direct, proxied) = if let Some(routing) = &self.routing {
            if !matches!(routing.policy.redirects, Redirects::None) {
                return Err(HttpError::Redirect);
            }
            self.select_client(routing, url).await?
        } else {
            (self.direct.clone(), false)
        };
        Ok(Self {
            direct,
            routing: None,
            pinned: Some((url.clone(), proxied)),
        })
    }
    pub async fn execute(&self, request: Request) -> Result<Response, HttpError> {
        if let Some((target, proxied)) = &self.pinned {
            if request.url() != target {
                return Err(HttpError::Redirect);
            }
            return self
                .direct
                .execute(request)
                .await
                .map_err(|error| request_error(error, *proxied))
                .and_then(check_proxy_response);
        }
        let Some(routing) = &self.routing else {
            return check_proxy_response(self.direct.execute(request).await?);
        };
        let deadline = request
            .timeout()
            .copied()
            .or(routing.policy.timeout)
            .map(|timeout| tokio::time::Instant::now() + timeout);
        let work = self.execute_routed(request, routing, deadline);
        match deadline {
            Some(deadline) => tokio::time::timeout_at(deadline, work)
                .await
                .map_err(|_| HttpError::Timeout)?,
            None => work.await,
        }
    }

    async fn select_client(
        &self,
        routing: &Routing,
        url: &Url,
    ) -> Result<(Client, bool), HttpError> {
        let settings = &routing.policy;
        let proxy = if settings.direct {
            None
        } else {
            #[cfg(test)]
            let injected = match &settings.test_route {
                Some(select) => Some(select(url.clone()).await),
                None => None,
            };
            #[cfg(not(test))]
            let injected: Option<Result<Option<Url>, RouteError>> = None;
            let result = match injected {
                Some(result) => result,
                None => network_policy::route(url).await,
            };
            result.map_err(|error| {
                tracing::warn!(target: "clew::network", event = "host_route_failed", reason = %error);
                HttpError::Route(error)
            })?
        };
        if tracing::enabled!(tracing::Level::DEBUG) {
            let facts = network_policy::diagnostics();
            tracing::debug!(target: "clew::network", event = "host_route_selected",
                route = if proxy.is_some() { "proxy" } else { "direct" },
                mode = if settings.direct { "direct" } else { facts.as_ref().map(|d| d.mode).unwrap_or("auto") },
                source = if settings.direct { "explicit-direct" } else { facts.as_ref().map(|d| d.source).unwrap_or("loopback") },
                scope = facts.as_ref().map(|d| d.scope).unwrap_or("none"),
                bypass_rules = facts.as_ref().map(|d| d.bypass_rules).unwrap_or(0),
                proxy_scheme = proxy.as_ref().map(|p| p.scheme()).unwrap_or(""),
                proxy_host = proxy.as_ref().and_then(|p| p.host_str()).unwrap_or(""),
                proxy_port = proxy.as_ref().and_then(|p| p.port_or_known_default()).unwrap_or(0));
        }
        let client = if let Some(proxy) = &proxy {
            let mut pools = routing
                .pools
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if let Some(client) = pools.get(proxy) {
                client.clone()
            } else {
                let client = settings
                    .make_client(Some(proxy))
                    .map_err(HttpError::Proxy)?;
                // PAC can name new routes over time. Evict an old cached pool, not
                // active requests, whose cloned client remains alive.
                if pools.len() >= 64
                    && let Some(old) = pools.keys().next().cloned()
                {
                    pools.remove(&old);
                }
                pools.insert(proxy.clone(), client.clone());
                client
            }
        } else {
            self.direct.clone()
        };
        Ok((client, proxy.is_some()))
    }

    async fn execute_routed(
        &self,
        mut request: Request,
        routing: &Routing,
        deadline: Option<tokio::time::Instant>,
    ) -> Result<Response, HttpError> {
        let settings = &routing.policy;
        let limit = match settings.redirects {
            Redirects::None => 0,
            Redirects::Ordinary => 10,
            Redirects::Catalog => 5,
        };
        let catalog = matches!(settings.redirects, Redirects::Catalog);
        for hop in 0.. {
            if catalog && (request.method() != Method::GET || !valid_catalog_url(request.url())) {
                return Err(HttpError::Redirect);
            }
            let (client, proxied) = self.select_client(routing, request.url()).await?;
            // Remaining total timeout must survive route preparation and redirects.
            if let Some(deadline) = deadline {
                *request.timeout_mut() = Some(
                    deadline
                        .checked_duration_since(tokio::time::Instant::now())
                        .ok_or(HttpError::Timeout)?,
                );
            }

            let previous = request.url().clone();
            let method = request.method().clone();
            let mut headers = request.headers().clone();
            // A streaming request is never replayed if it cannot be cloned.
            let replay = if limit > 0 { request.try_clone() } else { None };
            let response = client
                .execute(request)
                .await
                .map_err(|error| request_error(error, proxied))?;
            let response = check_proxy_response(response)?;
            if limit == 0 || !is_redirect(response.status()) {
                return Ok(response);
            }
            let location = response
                .headers()
                .get(header::LOCATION)
                .and_then(|value| value.to_str().ok());
            let Some(location) = location else {
                return if catalog {
                    Err(HttpError::Redirect)
                } else {
                    Ok(response)
                };
            };
            if hop >= limit {
                return Err(HttpError::Redirect);
            }
            let next = match previous.join(location) {
                Ok(next) => next,
                Err(_) if !catalog => return Ok(response),
                Err(_) => return Err(HttpError::Redirect),
            };
            // Catalog only: enforce the original raw authority as well, since
            // URL normalization can erase an empty userinfo marker.
            if catalog
                && (!valid_catalog_url(&next)
                    || raw_has_userinfo(location)
                    || location
                        .chars()
                        .any(|ch| ch.is_whitespace() || ch.is_control() || ch == '\\'))
            {
                return Err(HttpError::Redirect);
            }
            if !matches!(next.scheme(), "http" | "https")
                || (settings.https_only && next.scheme() != "https")
            {
                return Err(HttpError::Redirect);
            }
            if next.origin() != previous.origin() {
                for name in [
                    header::AUTHORIZATION,
                    header::PROXY_AUTHORIZATION,
                    header::COOKIE,
                    header::HOST,
                    header::HeaderName::from_static("cookie2"),
                    header::HeaderName::from_static("x-api-key"),
                    header::HeaderName::from_static("x-goog-api-key"),
                    header::HeaderName::from_static("api-key"),
                    header::HeaderName::from_static("www-authenticate"),
                ] {
                    headers.remove(name);
                }
            }
            // Preserve method semantics of reqwest's ordinary 301/302/303
            // handling. Never convert a 307/308 into a different request.
            let drop_body = response.status() == StatusCode::SEE_OTHER
                || (matches!(
                    response.status(),
                    StatusCode::MOVED_PERMANENTLY | StatusCode::FOUND
                ) && method == Method::POST);
            if drop_body {
                for name in [
                    header::CONTENT_LENGTH,
                    header::CONTENT_TYPE,
                    header::CONTENT_ENCODING,
                    header::TRANSFER_ENCODING,
                ] {
                    headers.remove(name);
                }
                request = Request::new(
                    if method == Method::HEAD {
                        Method::HEAD
                    } else {
                        Method::GET
                    },
                    next,
                );
            } else if let Some(mut cloned) = replay {
                *cloned.url_mut() = next;
                request = cloned;
            } else {
                return Ok(response);
            }
            *request.headers_mut() = headers;
            // The discarded response releases the old body before the new route.
            drop(response);
        }
        unreachable!("redirect loop is bounded")
    }
}

fn check_proxy_response(response: Response) -> Result<Response, HttpError> {
    if response.status() == StatusCode::PROXY_AUTHENTICATION_REQUIRED {
        Err(HttpError::ProxyAuthentication)
    } else {
        Ok(response)
    }
}

fn request_error(error: Error, proxied: bool) -> HttpError {
    if proxied && error.is_connect() {
        HttpError::Proxy(error)
    } else {
        HttpError::Reqwest(error)
    }
}

fn is_redirect(status: StatusCode) -> bool {
    matches!(
        status,
        StatusCode::MOVED_PERMANENTLY
            | StatusCode::FOUND
            | StatusCode::SEE_OTHER
            | StatusCode::TEMPORARY_REDIRECT
            | StatusCode::PERMANENT_REDIRECT
    )
}

fn valid_catalog_url(url: &Url) -> bool {
    url.scheme() == "https"
        && url.host().is_some()
        && url.username().is_empty()
        && url.password().is_none()
        && url.port() != Some(0)
}

fn raw_has_userinfo(location: &str) -> bool {
    let authority = location
        .strip_prefix("//")
        .or_else(|| location.split_once("://").map(|(_, tail)| tail));
    authority.is_some_and(|tail| {
        tail.split(['/', '?', '#'])
            .next()
            .is_some_and(|value| value.contains('@'))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    async fn proxy(response: &'static str) -> (Url, tokio::task::JoinHandle<String>) {
        let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = Url::parse(&format!("http://{}", server.local_addr().unwrap())).unwrap();
        let task = tokio::spawn(async move {
            let (mut socket, _) = server.accept().await.unwrap();
            let mut request = Vec::new();
            while !request.ends_with(b"\r\n\r\n") {
                request.push(socket.read_u8().await.unwrap());
                assert!(request.len() < 16384);
            }
            socket.write_all(response.as_bytes()).await.unwrap();
            String::from_utf8(request).unwrap()
        });
        (url, task)
    }

    #[tokio::test]
    async fn full_url_redirect_reselects_proxy_even_for_same_origin() {
        let (first, read_first) = proxy("HTTP/1.1 302 Found\r\nLocation: /next?route=other\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").await;
        let (second, read_second) =
            proxy("HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok").await;
        let builder = http_client_builder()
            .timeout(Duration::from_secs(3))
            .route_for_tests(move |target| {
                let route = if target.path() == "/next" {
                    second.clone()
                } else {
                    first.clone()
                };
                async move { Ok(Some(route)) }
            });
        let client = builder.build().unwrap();
        let response = client
            .send(client.get("http://fixture.invalid/first"))
            .await
            .unwrap();
        assert_eq!(response.text().await.unwrap(), "ok");
        assert!(
            read_first
                .await
                .unwrap()
                .starts_with("GET http://fixture.invalid/first ")
        );
        assert!(
            read_second
                .await
                .unwrap()
                .starts_with("GET http://fixture.invalid/next?route=other ")
        );
    }

    #[tokio::test]
    async fn redirected_origin_never_gets_previous_credentials() {
        let (first, read_first) = proxy("HTTP/1.1 302 Found\r\nLocation: http://other.invalid/next\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").await;
        let (second, read_second) =
            proxy("HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok").await;
        let builder = http_client_builder()
            .timeout(Duration::from_secs(3))
            .route_for_tests(move |target| {
                let route = if target.host_str() == Some("other.invalid") {
                    second.clone()
                } else {
                    first.clone()
                };
                async move { Ok(Some(route)) }
            });
        let client = builder.build().unwrap();
        let response = client
            .send(
                client
                    .get("http://fixture.invalid/first")
                    .bearer_auth("fixture-only")
                    .header(header::COOKIE, "test=private")
                    .header("x-api-key", "secret-a")
                    .header("x-goog-api-key", "secret-b")
                    .header("api-key", "secret-c"),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        let first = read_first.await.unwrap().to_lowercase();
        assert!(first.contains("authorization: bearer fixture-only"));
        let second = read_second.await.unwrap().to_lowercase();
        assert!(
            !second.contains("authorization:")
                && !second.contains("cookie:")
                && !second.contains("api-key:")
        );
    }

    #[tokio::test]
    async fn proxy_auth_percent_encoding_is_applied_exactly_once() {
        use base64::Engine;
        let (proxy, worker) =
            proxy("HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok").await;
        let proxy = Url::parse(&format!(
            "http://us%2540er:p%40ss%3A%2F%2540@{}:{}",
            proxy.host_str().unwrap(),
            proxy.port().unwrap()
        ))
        .unwrap();
        let client = http_client_builder()
            .proxy_for_tests(proxy)
            .timeout(Duration::from_secs(2))
            .build()
            .unwrap();
        assert_eq!(
            client
                .send(client.get("http://fixture.invalid/"))
                .await
                .unwrap()
                .status(),
            200
        );
        let request = worker.await.unwrap();
        let auth = request
            .lines()
            .filter_map(|line| line.split_once(':'))
            .find_map(|(name, value)| {
                name.eq_ignore_ascii_case("proxy-authorization")
                    .then_some(value.trim())
            });
        let expected = format!(
            "Basic {}",
            base64::engine::general_purpose::STANDARD.encode(b"us%40er:p@ss:/%40")
        );
        assert_eq!(auth, Some(expected.as_str()));
    }

    #[tokio::test]
    async fn proxy_authentication_failure_is_safe_and_specific() {
        let (endpoint, worker)=proxy("HTTP/1.1 407 Proxy Authentication Required\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").await;
        let client = http_client_builder()
            .proxy_for_tests(endpoint)
            .build()
            .unwrap();
        let error = client
            .send(client.get("http://fixture.invalid/private?token=secret"))
            .await
            .unwrap_err();
        assert_eq!(error.to_string(), "HTTP proxy authentication failed");
        assert!(!format!("{error:?}").contains("secret"));
        worker.await.unwrap();
    }

    #[tokio::test]
    async fn chosen_proxy_failure_does_not_fallback_to_direct() {
        let destination = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let dead = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let proxy = Url::parse(&format!("http://{}", dead.local_addr().unwrap())).unwrap();
        drop(dead);
        let builder = http_client_builder()
            .timeout(Duration::from_secs(2))
            .route_for_tests(move |_| {
                let proxy = proxy.clone();
                async move { Ok(Some(proxy)) }
            });
        let client = builder.build().unwrap();
        let error = client
            .send(client.get(format!("http://{}/", destination.local_addr().unwrap())))
            .await
            .unwrap_err();
        assert!(error.is_proxy() && error.is_connect());
        assert_eq!(error.to_string(), "HTTP connection refused");
        assert!(!format!("{error:?}").contains("127.0.0.1"));
        assert!(
            tokio::time::timeout(Duration::from_millis(40), destination.accept())
                .await
                .is_err()
        );
    }

    #[tokio::test]
    async fn pinned_exchange_resolves_before_send_and_cannot_change_destination() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let (hop, worker) =
            proxy("HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok").await;
        let routes = Arc::new(AtomicUsize::new(0));
        let called = routes.clone();
        let client = http_client_builder()
            .no_redirects()
            .no_retries()
            .timeout(Duration::from_secs(2))
            .route_for_tests(move |_| {
                called.fetch_add(1, Ordering::SeqCst);
                let hop = hop.clone();
                async move { Ok(Some(hop)) }
            })
            .build()
            .unwrap();
        let url = Url::parse("http://fixture.invalid/rotate").unwrap();
        let prepared = client.pin_no_redirect(&url).await.unwrap();
        assert_eq!(routes.load(Ordering::SeqCst), 1);
        assert!(matches!(
            prepared
                .send(prepared.post("http://fixture.invalid/other"))
                .await,
            Err(HttpError::Redirect)
        ));
        assert_eq!(routes.load(Ordering::SeqCst), 1);
        assert_eq!(
            prepared
                .send(prepared.post(url).body("refresh=fixture"))
                .await
                .unwrap()
                .status(),
            200
        );
        assert_eq!(routes.load(Ordering::SeqCst), 1);
        assert!(
            worker
                .await
                .unwrap()
                .starts_with("POST http://fixture.invalid/rotate ")
        );
    }

    #[tokio::test]
    async fn no_redirects_does_not_resolve_or_send_followup() {
        let (hop, worker) = proxy("HTTP/1.1 307 Temporary Redirect\r\nLocation: http://fixture.invalid/no-follow\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").await;
        let client = http_client_builder()
            .proxy_for_tests(hop)
            .no_redirects()
            .no_retries()
            .timeout(Duration::from_secs(2))
            .build()
            .unwrap();
        let response = client
            .send(client.post("http://fixture.invalid/first").body("payload"))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::TEMPORARY_REDIRECT);
        assert!(
            worker
                .await
                .unwrap()
                .starts_with("POST http://fixture.invalid/first ")
        );
    }
}
