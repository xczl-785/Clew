//! OAuth HTTP never inherits a proxy, follows redirects, retries, or logs the
//! remote URL/headers/body. DNS restrictions apply to the actual connect path.

use super::OAuthError;
use futures::TryStreamExt;
use reqwest::{
    Client, Method, Response,
    dns::{Addrs, Name, Resolve, Resolving},
    redirect::Policy,
};
use std::{io, net::IpAddr, sync::Arc, time::Duration};
use tracing::instrument::WithSubscriber;
use url::{Host, Url};

const MAX_RESPONSE: usize = 64 * 1024;
const MAX_REQUEST: usize = 32 * 1024;
const MAX_URL: usize = 4096;

#[derive(Clone)]
pub(super) struct Http {
    client: Client,
    #[cfg(test)]
    allow_fixture_loopback: bool,
}

pub(in crate::mcp) fn build_resource_client() -> Result<Client, OAuthError> {
    Client::builder()
        .no_proxy()
        .redirect(Policy::none())
        .retry(reqwest::retry::never())
        .dns_resolver(Arc::new(PublicResolver))
        .connect_timeout(Duration::from_secs(4))
        .build()
        .map_err(|_| OAuthError::DiscoveryUnavailable)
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
            client,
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
        if let Some(Host::Domain(domain)) = url.host() {
            resolve_public(domain)
                .await
                .map_err(|_| OAuthError::PolicyDenied)?;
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
        let response = self
            .client
            .request(method, url.clone())
            .headers(headers)
            .body(body)
            .send()
            .with_subscriber(quiet())
            .await
            .map_err(|_| OAuthError::DiscoveryUnavailable)?;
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

async fn resolve_public(host: &str) -> io::Result<Vec<std::net::SocketAddr>> {
    if !public_hostname(host) {
        return Err(io::Error::other("OAuth DNS destination rejected"));
    }
    let addresses = tokio::net::lookup_host((host, 0))
        .await?
        .collect::<Vec<_>>();
    if addresses.is_empty()
        || addresses.len() > 32
        || addresses.iter().any(|entry| !public_address(entry.ip()))
    {
        return Err(io::Error::other("OAuth DNS destination rejected"));
    }
    Ok(addresses)
}

struct PublicResolver;

impl Resolve for PublicResolver {
    fn resolve(&self, name: Name) -> Resolving {
        Box::pin(
            async move { Ok(Box::new(resolve_public(name.as_str()).await?.into_iter()) as Addrs) },
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
