//! GitHub App device authorization for the built-in GitHub connector.
//! Both back-channel endpoints are fixed. Only the short user code and the
//! verification URI belong in the UI. Dropping the polling future stops it.

use super::{NETWORK_DEADLINE, OAuthError, http, tokens};
use reqwest::{Method, header};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::time::{Instant, sleep, timeout_at};

pub const VERIFICATION_URI: &str = "https://github.com/login/device";
const DEVICE_ENDPOINT: &str = "https://github.com/login/device/code";
const TOKEN_ENDPOINT: &str = "https://github.com/login/oauth/access_token";
const INVALID: &str = "github_device_invalid_response";
const UNAVAILABLE: &str = "github_device_unavailable";
const EXPIRED: &str = "github_device_expired";
const CLIENT_ERROR: &str = "github_device_invalid_client";

pub fn client_id() -> Option<&'static str> {
    option_env!("CLEW_GITHUB_APP_CLIENT_ID").filter(|id| valid_client_id(id))
}

fn valid_client_id(id: &str) -> bool {
    tokens::valid_client(id)
        && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.')
        && id.as_bytes()[0].is_ascii_alphanumeric()
}

pub struct Challenge {
    pub user_code: String,
    pub expires_in: u64,
    client_id: String,
    device_code: String,
    deadline: Instant,
    interval: u64,
    http: http::Http,
}

/// Protected storage only. Never send this structure in a renderer response.
#[derive(Serialize, Deserialize, PartialEq, Eq)]
pub struct Tokens {
    pub access_token: String,
    pub refresh_token: Option<String>,
    pub expires_at: Option<u64>,
    pub refresh_token_expires_at: Option<u64>,
}

#[derive(Deserialize)]
struct DeviceReply {
    user_code: String,
    verification_uri: String,
    device_code: String,
    expires_in: u64,
    #[serde(default = "default_interval")]
    interval: u64,
}
fn default_interval() -> u64 {
    5
}

#[derive(Deserialize)]
struct TokenReply {
    token_type: String,
    access_token: String,
    refresh_token: Option<String>,
    expires_in: Option<u64>,
    refresh_token_expires_in: Option<u64>,
}

impl TokenReply {
    fn grant(self, now: u64) -> Result<Tokens, &'static str> {
        if !self.token_type.eq_ignore_ascii_case("bearer")
            || !tokens::valid_access(&self.access_token)
        {
            return Err(INVALID);
        }
        if self
            .refresh_token
            .as_deref()
            .is_some_and(|token| !tokens::valid_access(token))
        {
            return Err(INVALID);
        }
        let expires = |seconds: u64| {
            now.checked_add(seconds)
                .filter(|_| seconds > 0)
                .ok_or(INVALID)
        };
        let expires_at = self.expires_in.map(expires).transpose()?;
        let refresh_token_expires_at = self.refresh_token_expires_in.map(expires).transpose()?;
        Ok(Tokens {
            access_token: self.access_token,
            refresh_token: self.refresh_token,
            expires_at,
            refresh_token_expires_at,
        })
    }
}

// GitHub can return an OAuth error in an HTTP 200 response.
#[derive(Deserialize)]
#[serde(untagged)]
enum Reply<T> {
    Error {
        error: String,
        interval: Option<u64>,
    },
    Success(T),
}

fn error_code(error: &str) -> &'static str {
    match error {
        "expired_token" | "incorrect_device_code" | "bad_verification_code" => EXPIRED,
        "access_denied" => "github_device_denied",
        "device_flow_disabled" => "github_device_disabled",
        "incorrect_client_credentials" => CLIENT_ERROR,
        "bad_refresh_token" | "invalid_grant" => "github_refresh_invalid",
        _ => UNAVAILABLE,
    }
}

async fn post<T: DeserializeOwned>(
    client: &http::Http,
    endpoint: &str,
    fields: &[(&str, &str)],
    rotating: bool,
    deadline: Instant,
) -> Result<Reply<T>, OAuthError> {
    let url = client.endpoint(endpoint)?;
    let body = url::form_urlencoded::Serializer::new(String::new())
        .extend_pairs(fields.iter().copied())
        .finish();
    let mut headers = header::HeaderMap::new();
    headers.insert(
        header::ACCEPT,
        header::HeaderValue::from_static("application/json"),
    );
    headers.insert(
        header::CONTENT_TYPE,
        header::HeaderValue::from_static("application/x-www-form-urlencoded"),
    );
    headers.insert(header::USER_AGENT, header::HeaderValue::from_static("Clew"));
    if Instant::now() >= deadline {
        return Err(OAuthError::Timeout);
    }
    timeout_at(deadline, async {
        let response = client
            .send_inner(Method::POST, &url, headers, body.into_bytes(), rotating)
            .await?;
        let status = response.status();
        if !status.is_success() && !status.is_client_error() {
            return Err(OAuthError::RefreshUnconfirmed);
        }
        let bytes = http::bytes(response)
            .await
            .map_err(|_| OAuthError::RefreshUnconfirmed)?;
        let reply = serde_json::from_slice(&bytes).map_err(|_| {
            if rotating {
                OAuthError::RefreshUnconfirmed
            } else {
                OAuthError::InvalidToken
            }
        })?;
        if !status.is_success() && matches!(reply, Reply::Success(_)) {
            return Err(OAuthError::RefreshUnconfirmed);
        }
        Ok(reply)
    })
    .await
    .map_err(|_| {
        if rotating {
            OAuthError::RefreshUnconfirmed
        } else {
            OAuthError::Timeout
        }
    })?
}

fn login_failure(error: OAuthError) -> &'static str {
    match error {
        OAuthError::InvalidToken => INVALID,
        OAuthError::Timeout => "github_device_timeout",
        _ => UNAVAILABLE,
    }
}

pub async fn start(client_id: &str) -> Result<Challenge, &'static str> {
    if !valid_client_id(client_id) {
        return Err(CLIENT_ERROR);
    }
    let http = http::Http::new().map_err(|_| UNAVAILABLE)?;
    let started = Instant::now();
    let reply = match post::<DeviceReply>(
        &http,
        DEVICE_ENDPOINT,
        &[("client_id", client_id)],
        false,
        Instant::now() + NETWORK_DEADLINE,
    )
    .await
    .map_err(login_failure)?
    {
        Reply::Error { error, .. } => return Err(error_code(&error)),
        Reply::Success(reply) => reply,
    };
    if reply.verification_uri != VERIFICATION_URI
        || !tokens::valid_access(&reply.device_code)
        || reply.user_code.len() != 9
        || !reply.user_code.bytes().enumerate().all(|(i, b)| {
            if i == 4 {
                b == b'-'
            } else {
                b.is_ascii_alphanumeric()
            }
        })
        || reply.interval == 0
        || reply.interval >= reply.expires_in
    {
        return Err(INVALID);
    }
    Ok(Challenge {
        user_code: reply.user_code,
        expires_in: reply.expires_in,
        client_id: client_id.to_owned(),
        device_code: reply.device_code,
        deadline: started
            .checked_add(Duration::from_secs(reply.expires_in))
            .ok_or(INVALID)?,
        interval: reply.interval,
        http,
    })
}

fn now() -> Result<u64, &'static str> {
    Ok(SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| UNAVAILABLE)?
        .as_secs())
}

impl Reply<TokenReply> {
    fn poll(self, interval: &mut u64, started: u64) -> Result<Option<Tokens>, &'static str> {
        match self {
            Self::Success(reply) => reply.grant(started).map(Some),
            Self::Error { error, .. } if error == "authorization_pending" => Ok(None),
            Self::Error {
                error,
                interval: next,
            } if error == "slow_down" => {
                *interval = interval
                    .checked_add(5)
                    .ok_or(INVALID)?
                    .max(next.unwrap_or_default());
                Ok(None)
            }
            Self::Error { error, .. } => Err(error_code(&error)),
        }
    }
}

pub async fn finish(challenge: Challenge) -> Result<Tokens, &'static str> {
    finish_at(challenge, TOKEN_ENDPOINT).await
}
async fn finish_at(mut challenge: Challenge, token_endpoint: &str) -> Result<Tokens, &'static str> {
    timeout_at(challenge.deadline, async {
        loop {
            let delay = Duration::from_secs(challenge.interval);
            if delay >= challenge.deadline.saturating_duration_since(Instant::now()) {
                return Err(EXPIRED);
            }
            sleep(delay).await;
            let started = now()?;
            let reply = post::<TokenReply>(
                &challenge.http,
                token_endpoint,
                &[
                    ("client_id", &challenge.client_id),
                    ("device_code", &challenge.device_code),
                    ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
                ],
                false,
                Instant::now() + NETWORK_DEADLINE,
            )
            .await;
            let reply = match reply {
                Ok(reply) => reply,
                Err(
                    OAuthError::DiscoveryUnavailable
                    | OAuthError::NetworkProxy
                    | OAuthError::Timeout
                    | OAuthError::RefreshUnconfirmed,
                ) => {
                    challenge.interval = challenge.interval.saturating_mul(2).min(60);
                    continue;
                }
                Err(error) => return Err(login_failure(error)),
            };
            if let Some(tokens) = reply.poll(&mut challenge.interval, started)? {
                return Ok(tokens);
            }
        }
    })
    .await
    .map_err(|_| EXPIRED)?
}

/// Resolve the fixed token endpoint before its durable rotating-grant claim.
pub async fn prepare_refresh() -> Result<PreparedRefresh, OAuthError> {
    prepare_refresh_with(http::Http::new()?).await
}

async fn prepare_refresh_with(client: http::Http) -> Result<PreparedRefresh, OAuthError> {
    let deadline = Instant::now() + NETWORK_DEADLINE;
    let url = client.endpoint(TOKEN_ENDPOINT)?;
    let http = timeout_at(deadline, client.pin_token(&url))
        .await
        .map_err(|_| OAuthError::Timeout)??;
    Ok(PreparedRefresh { http, deadline })
}

pub struct PreparedRefresh {
    http: http::Http,
    deadline: Instant,
}

impl PreparedRefresh {
    pub async fn send(self, client_id: &str, refresh_token: &str) -> Result<Tokens, OAuthError> {
        self.send_to(TOKEN_ENDPOINT, client_id, refresh_token).await
    }
    async fn send_to(
        self,
        endpoint: &str,
        client_id: &str,
        refresh_token: &str,
    ) -> Result<Tokens, OAuthError> {
        if !valid_client_id(client_id) || !tokens::valid_access(refresh_token) {
            return Err(OAuthError::RefreshRejected);
        }
        let started = now().map_err(|_| OAuthError::DiscoveryUnavailable)?;
        match post::<TokenReply>(
            &self.http,
            endpoint,
            &[
                ("client_id", client_id),
                ("grant_type", "refresh_token"),
                ("refresh_token", refresh_token),
            ],
            true,
            self.deadline,
        )
        .await?
        {
            Reply::Success(mut reply) => {
                if reply.refresh_token.is_none() {
                    reply.refresh_token = Some(refresh_token.to_owned());
                }
                reply
                    .grant(started)
                    .map_err(|_| OAuthError::RefreshUnconfirmed)
            }
            Reply::Error { error, .. } if error_code(&error) == "github_refresh_invalid" => {
                Err(OAuthError::RefreshRejected)
            }
            Reply::Error { .. } => Err(OAuthError::RefreshUnconfirmed),
        }
    }
}

pub async fn refresh(client_id: &str, refresh_token: &str) -> Result<Tokens, OAuthError> {
    if !valid_client_id(client_id) || !tokens::valid_access(refresh_token) {
        return Err(OAuthError::RefreshRejected);
    }
    prepare_refresh()
        .await?
        .send(client_id, refresh_token)
        .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn device_refresh_prepares_fixed_token_route_before_claim() {
        use std::sync::{
            Arc,
            atomic::{AtomicUsize, Ordering},
        };
        let selected = Arc::new(AtomicUsize::new(0));
        let http = http::Http::for_tests(
            crate::http_client_builder()
                .https_only(true)
                .no_redirects()
                .no_retries()
                .route_for_tests({
                    let selected = selected.clone();
                    move |url| {
                        assert_eq!(url.as_str(), TOKEN_ENDPOINT);
                        selected.fetch_add(1, Ordering::SeqCst);
                        std::future::pending()
                    }
                })
                .build()
                .unwrap(),
        );
        assert_eq!(
            prepare_refresh_with(http).await.err(),
            Some(OAuthError::Timeout)
        );
        assert_eq!(selected.load(Ordering::SeqCst), 1);
    }

    fn reply(body: &str) -> Reply<TokenReply> {
        serde_json::from_str(body).unwrap()
    }

    #[test]
    fn pending_and_slow_down_are_the_only_polling_states() {
        let mut delay = 5;
        for (body, expected) in [
            (r#"{"error":"authorization_pending"}"#, 5),
            (r#"{"error":"slow_down","interval":12}"#, 12),
            (r#"{"error":"slow_down"}"#, 17),
        ] {
            assert!(reply(body).poll(&mut delay, 0).unwrap().is_none());
            assert_eq!(delay, expected);
        }
        assert_eq!(
            reply(r#"{"error":"expired_token"}"#)
                .poll(&mut delay, 0)
                .err(),
            Some(EXPIRED)
        );
        assert_eq!(
            reply(r#"{"error":"access_denied","access_token":"unexpected","token_type":"bearer"}"#)
                .poll(&mut delay, 0)
                .err(),
            Some("github_device_denied")
        );
        assert_eq!(error_code("bad_refresh_token"), "github_refresh_invalid");
        assert_eq!(error_code("unknown provider text"), UNAVAILABLE);
    }

    #[test]
    fn rotating_grants_require_both_lifetimes_and_valid_tokens() {
        let grant = reply(r#"{"token_type":"bearer","access_token":"ghu_test","expires_in":60,"refresh_token":"ghr_test","refresh_token_expires_in":120}"#)
            .poll(&mut 5, 100).unwrap().unwrap();
        assert_eq!(grant.expires_at, Some(160));
        assert_eq!(grant.refresh_token_expires_at, Some(220));
        assert_eq!(grant.refresh_token.as_deref(), Some("ghr_test"));
        for bad in [
            r#"{"token_type":"bearer","access_token":"invalid token"}"#,
            r#"{"token_type":"other","access_token":"access"}"#,
        ] {
            assert_eq!(reply(bad).poll(&mut 5, 100).err(), Some(INVALID));
        }
    }

    #[tokio::test]
    async fn invalid_client_never_starts_authorization() {
        for id in ["", "bad id", "https://wrong.example", "\n", "..."] {
            assert_eq!(start(id).await.err(), Some(CLIENT_ERROR));
        }
        assert!(valid_client_id("Iv1.example"));
    }
}

#[cfg(test)]
#[test]
fn github_optional_lifetimes_and_default_poll_interval_are_supported() {
    let reply: DeviceReply = serde_json::from_value(serde_json::json!({
        "user_code":"ABCD-EFGH", "verification_uri":VERIFICATION_URI,
        "device_code":"synthetic", "expires_in":900
    }))
    .unwrap();
    assert_eq!(reply.interval, 5);
    let reply: TokenReply = serde_json::from_value(serde_json::json!({
        "token_type":"bearer", "access_token":"synthetic", "expires_in":60,
        "refresh_token":"synthetic-refresh"
    }))
    .unwrap();
    let tokens = reply.grant(100).unwrap();
    assert_eq!(tokens.refresh_token.as_deref(), Some("synthetic-refresh"));
    assert_eq!(tokens.refresh_token_expires_at, None);
}

#[cfg(test)]
#[tokio::test]
async fn device_poll_recovers_from_transient_503_and_refresh_keeps_omitted_refresh_token() {
    use super::tests::{json_reply, peer};
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };
    let requests = Arc::new(AtomicUsize::new(0));
    let count = requests.clone();
    let peer = peer(move |_, _| {
        if count.fetch_add(1, Ordering::SeqCst) == 0 {
            json_reply("503 Service Unavailable", &serde_json::json!({"error":"invalid_grant"}))
        } else {
            json_reply("200 OK", &serde_json::json!({"token_type":"bearer","access_token":"synthetic-access","expires_in":60}))
        }
    }).await;
    let http = || {
        http::Http::for_tests(
            reqwest::Client::builder()
                .no_proxy()
                .redirect(reqwest::redirect::Policy::none())
                .build()
                .unwrap(),
        )
    };
    let tokens = finish_at(
        Challenge {
            user_code: "ABCD-EFGH".into(),
            expires_in: 30,
            client_id: "client".into(),
            device_code: "synthetic-device".into(),
            deadline: Instant::now() + Duration::from_secs(30),
            interval: 1,
            http: http(),
        },
        &peer.url,
    )
    .await
    .unwrap();
    assert_eq!(tokens.access_token, "synthetic-access");
    assert_eq!(requests.load(Ordering::SeqCst), 2);
    let rotated = PreparedRefresh {
        http: http(),
        deadline: Instant::now() + NETWORK_DEADLINE,
    }
    .send_to(&peer.url, "client", "prior-refresh")
    .await
    .unwrap();
    assert_eq!(rotated.refresh_token.as_deref(), Some("prior-refresh"));
}
