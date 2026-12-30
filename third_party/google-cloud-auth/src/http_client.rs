// Copyright 2026 Google LLC
// Modified by Clew for credential-owned HTTP transport; see UPSTREAM.md.
//
// Licensed under the Apache License, Version 2.0 (the "License");
// you may not use this file except in compliance with the License.
// You may obtain a copy of the License at
//
//     https://www.apache.org/licenses/LICENSE-2.0
//
// Unless required by applicable law or agreed to in writing, software
// distributed under the License is distributed on an "AS IS" BASIS,
// WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
// See the License for the specific language governing permissions and
// limitations under the License.

//! Shared HTTP client constructors for authentication requests.
//!
//! Authentication endpoints must not follow HTTP redirects automatically, as
//! redirects can leak sensitive headers or POST payloads (refresh tokens,
//! subject tokens, signed assertions) across origins or downgrade HTTPS
//! requests to plaintext HTTP.

// Clew adaptation: expose a credential-owned request transport, in addition
// to the upstream no-redirect/default and direct metadata constructors.
use crate::errors::{self, CredentialsError};
use reqwest::{Client, ClientBuilder, Request, RequestBuilder, Response, redirect::Policy};
use std::{fmt, future::Future, pin::Pin, sync::Arc, time::Duration};

/// Request configuration that the injected transport must honor.
#[derive(Clone, Copy, Debug, Default)]
pub struct RequestOptions {
    /// SDK-specific whole-request timeout when present.
    pub timeout: Option<Duration>,
}

type SendFuture = Pin<Box<dyn Future<Output = Result<Response, CredentialsError>> + Send>>;
type SendRequest = dyn Fn(Request, RequestOptions) -> SendFuture + Send + Sync;

/// Authentication request transport, owned by the credential instance.
/// The caller must not follow redirects or replay requests. Metadata requests
/// deliberately bypass this transport and retain Google's direct-only client.
#[derive(Clone, Default)]
pub struct Transport(Option<Arc<SendRequest>>);

impl fmt::Debug for Transport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Transport")
            .field("custom", &self.0.is_some())
            .finish()
    }
}

impl PartialEq for Transport {
    fn eq(&self, other: &Self) -> bool {
        match (&self.0, &other.0) {
            (None, None) => true,
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            _ => false,
        }
    }
}

impl Transport {
    /// Supply a per-request sender without changing ADC discovery or token caching.
    pub fn new<F, Fut>(send: F) -> Self
    where
        F: Fn(Request, RequestOptions) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<Response, CredentialsError>> + Send + 'static,
    {
        Self(Some(Arc::new(move |request, options| {
            Box::pin(send(request, options))
        })))
    }

    pub(crate) async fn send(
        &self,
        builder: RequestBuilder,
        options: RequestOptions,
        msg: &str,
    ) -> Result<Response, CredentialsError> {
        match &self.0 {
            Some(send) => {
                let mut request = builder
                    .build()
                    .map_err(|e| errors::from_http_error(e, msg))?;
                if let Some(timeout) = options.timeout {
                    *request.timeout_mut() = Some(timeout);
                }
                send(request, options).await
            }
            None => builder
                .send()
                .await
                .map_err(|e| errors::from_http_error(e, msg)),
        }
    }

    // Keep upstream GAX's original reqwest I/O classification when no
    // transport is injected; for injected failures preserve its explicit
    // CredentialsError retry certainty.
    pub(crate) async fn send_gax(
        &self,
        builder: RequestBuilder,
        msg: &str,
    ) -> google_cloud_gax::Result<Response> {
        use google_cloud_gax::error::Error as GaxError;
        if self.0.is_none() {
            return builder.send().await.map_err(GaxError::io);
        }
        self.send(builder, Default::default(), msg)
            .await
            .map_err(GaxError::authentication)
    }
}

/// Returns a [`ClientBuilder`] with automatic HTTP redirect following disabled.
pub(crate) fn client_builder() -> ClientBuilder {
    Client::builder().redirect(Policy::none())
}

/// Builds a [`Client`] with automatic HTTP redirect following disabled.
pub(crate) fn client() -> std::result::Result<Client, reqwest::Error> {
    client_builder().build()
}

/// Builds a [`Client`] for link-local metadata servers (such as GCE MDS and
/// AWS IMDS).
///
/// Configured to bypass environment proxies (so link-local metadata traffic is
/// never routed through `HTTP_PROXY`/`ALL_PROXY`) and disable HTTP redirects.
pub(crate) fn mds_client() -> std::result::Result<Client, reqwest::Error> {
    client_builder().no_proxy().build()
}

#[cfg(test)]
mod tests {
    use super::*;
    use httptest::{Expectation, Server, matchers::*, responders::*};
    use test_case::test_case;

    type TestResult = anyhow::Result<()>;

    #[test_case(301; "moved permanently")]
    #[test_case(302; "found")]
    #[test_case(307; "temporary redirect")]
    #[test_case(308; "permanent redirect")]
    #[tokio::test]
    async fn client_does_not_follow_redirects(code: u16) -> TestResult {
        let trap = Server::run();
        trap.expect(
            Expectation::matching(any())
                .times(0)
                .respond_with(status_code(200)),
        );

        let origin = Server::run();
        origin.expect(
            Expectation::matching(request::method_path("POST", "/token"))
                .times(2)
                .respond_with(
                    status_code(code).insert_header("Location", trap.url("/steal").to_string()),
                ),
        );

        let clients = [client()?, mds_client()?];
        for http in clients {
            let resp = http
                .post(origin.url("/token").to_string())
                .body("secret=payload")
                .send()
                .await?;
            assert_eq!(resp.status().as_u16(), code);
        }
        Ok(())
    }
}
