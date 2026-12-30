//! MCP uses the same host network as model requests. URL and credential
//! admission remain at the OAuth/MCP boundary; DNS belongs to the host.
use crate::http_client::{HttpClient, HttpError};
use reqwest::{Client, RequestBuilder, Response, Url};
use std::time::Duration;

pub(super) const CONNECT_TIMEOUT: Duration = Duration::from_secs(6);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Failure {
    Proxy,
    Connect,
    ConnectTimeout,
    Timeout,
    Unavailable,
}

impl Failure {
    pub(super) fn transport(error: HttpError) -> Self {
        if error.is_timeout() {
            if error.is_connect() {
                Self::ConnectTimeout
            } else {
                Self::Timeout
            }
        } else if error.is_proxy() {
            Self::Proxy
        } else if error.is_connect() {
            Self::Connect
        } else {
            Self::Unavailable
        }
    }
}

#[derive(Clone)]
pub(super) struct WireClient(HttpClient);

impl From<Client> for WireClient {
    fn from(client: Client) -> Self {
        Self(client.into())
    }
}
impl From<HttpClient> for WireClient {
    fn from(client: HttpClient) -> Self {
        Self(client)
    }
}
impl WireClient {
    pub(super) async fn pin_no_redirect(&self, url: &Url) -> Result<Self, Failure> {
        self.0
            .pin_no_redirect(url)
            .await
            .map(Self)
            .map_err(Failure::transport)
    }
    pub(super) fn request(&self, method: reqwest::Method, url: Url) -> RequestBuilder {
        self.0.request(method, url)
    }
    pub(super) async fn send(&self, request: RequestBuilder) -> Result<Response, Failure> {
        self.0.send(request).await.map_err(Failure::transport)
    }
}

#[cfg(test)]
#[path = "http_route_fixture.rs"]
pub(in crate::mcp) mod fixture;
