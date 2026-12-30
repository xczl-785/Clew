//! One native callback listener per login attempt. No system browser, renderer,
//! or request-supplied Host can create or change the trusted redirect URI.

use super::OAuthError;
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use oauth2::{AuthorizationCode, CsrfToken};
use ring::digest::{SHA256, digest};
use std::{net::Ipv4Addr, time::Duration};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
};

const MAX_HEADERS: usize = 8192;
const PEER_TIMEOUT: Duration = Duration::from_millis(800);
pub(super) const CLIENT_METADATA_CALLBACK_PATH: &str = "/mcp/oauth/callback";

pub(super) struct Listener {
    socket: TcpListener,
    authority: String,
    path: String,
    redirect_uri: String,
}

impl Listener {
    pub(super) async fn bind(issuer: &str) -> Result<Self, OAuthError> {
        // Keep distinct paths for registrations that may not use RFC 9207.
        let issuer_key = digest(&SHA256, issuer.as_bytes());
        Self::bind_path(format!(
            "{CLIENT_METADATA_CALLBACK_PATH}/{}",
            URL_SAFE_NO_PAD.encode(&issuer_key.as_ref()[..16])
        ))
        .await
    }

    pub(super) async fn bind_client_metadata() -> Result<Self, OAuthError> {
        Self::bind_path(CLIENT_METADATA_CALLBACK_PATH.to_owned()).await
    }

    async fn bind_path(path: String) -> Result<Self, OAuthError> {
        Self::bind_port(path, 0).await
    }
    pub(super) async fn bind_port(path: String, port: u16) -> Result<Self, OAuthError> {
        let socket = TcpListener::bind((Ipv4Addr::LOCALHOST, port))
            .await
            .map_err(|_| OAuthError::CallbackUnavailable)?;
        let authority = socket
            .local_addr()
            .map_err(|_| OAuthError::CallbackUnavailable)?
            .to_string();
        let redirect_uri = format!("http://{authority}{path}");
        Ok(Self {
            socket,
            authority,
            path,
            redirect_uri,
        })
    }

    pub(super) fn redirect_uri(&self) -> &str {
        &self.redirect_uri
    }

    // The Google browser handoff must leave the one-use code out of the final URL.
    async fn respond(&self, peer: &mut TcpStream, success: bool) {
        if self.redirect_uri != super::google::CALLBACK {
            return reply(peer, success).await;
        }
        let redirect = concat!(
            "HTTP/1.1 303 See Other\r\nLocation: /complete\r\n",
            "Cache-Control: no-store\r\nReferrer-Policy: no-referrer\r\n",
            "Connection: close\r\nContent-Length: 0\r\n\r\n"
        );
        let _ = peer.write_all(redirect.as_bytes()).await;
        let _ = peer.shutdown().await;
        let _ = tokio::time::timeout(Duration::from_secs(2), async {
            if let Ok((mut next, _)) = self.socket.accept().await
                && let Some(request) = read_headers(&mut next).await
                && request.starts_with(b"GET /complete ")
            {
                reply(&mut next, success).await
            }
        })
        .await;
    }

    pub(super) async fn wait(
        self,
        state: &CsrfToken,
        issuer: &str,
        require_iss: bool,
    ) -> Result<AuthorizationCode, OAuthError> {
        loop {
            let (mut peer, addr) = self
                .socket
                .accept()
                .await
                .map_err(|_| OAuthError::CallbackUnavailable)?;
            if !addr.ip().is_loopback() {
                continue;
            }
            let received = tokio::time::timeout(PEER_TIMEOUT, read_headers(&mut peer))
                .await
                .ok()
                .flatten()
                .and_then(|request| {
                    parse(
                        &request,
                        &self.authority,
                        &self.path,
                        state,
                        issuer,
                        require_iss,
                    )
                });
            match received {
                Some(Callback::Code(code)) => {
                    self.respond(&mut peer, true).await;
                    return Ok(AuthorizationCode::new(code));
                }
                Some(Callback::Denied) => {
                    self.respond(&mut peer, false).await;
                    return Err(OAuthError::CallbackDenied);
                }
                None => reply(&mut peer, false).await,
            }
        }
    }
}

async fn read_headers(peer: &mut TcpStream) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    let mut chunk = [0; 1024];
    while bytes.len() < MAX_HEADERS {
        let n = peer.read(&mut chunk).await.ok()?;
        if n == 0 || n > MAX_HEADERS - bytes.len() {
            return None;
        }
        bytes.extend_from_slice(&chunk[..n]);
        if let Some(end) = bytes.windows(4).position(|window| window == b"\r\n\r\n") {
            if end + 4 != bytes.len() {
                return None;
            }
            return Some(bytes);
        }
    }
    None
}

enum Callback {
    Code(String),
    Denied,
}

fn parse(
    bytes: &[u8],
    expected_host: &str,
    expected_path: &str,
    expected_state: &CsrfToken,
    expected_issuer: &str,
    require_iss: bool,
) -> Option<Callback> {
    let request = std::str::from_utf8(bytes).ok()?;
    let mut lines = request.split("\r\n");
    let mut request_line = lines.next()?.split_ascii_whitespace();
    if request_line.next()? != "GET" {
        return None;
    }
    let target = request_line.next()?;
    if request_line.next()? != "HTTP/1.1" || request_line.next().is_some() {
        return None;
    }
    let mut host = None;
    for line in lines.take_while(|line| !line.is_empty()) {
        let (key, value) = line.split_once(':')?;
        if key.eq_ignore_ascii_case("host") {
            if host.replace(value.trim()).is_some() {
                return None;
            }
        } else if key.eq_ignore_ascii_case("transfer-encoding")
            || key.eq_ignore_ascii_case("content-length") && value.trim() != "0"
        {
            return None;
        }
    }
    if host != Some(expected_host) || target.contains('#') {
        return None;
    }
    let (path, query) = target.split_once('?')?;
    if path != expected_path {
        return None;
    }
    let mut state = None;
    let mut issuer = None;
    let mut code = None;
    let mut error = None;
    for (key, value) in url::form_urlencoded::parse(query.as_bytes()) {
        let slot = match &*key {
            "state" => &mut state,
            "iss" => &mut issuer,
            "code" => &mut code,
            "error" => &mut error,
            _ => continue,
        };
        if value.is_empty()
            || value.chars().any(char::is_control)
            || value.contains('\u{fffd}')
            || slot.replace(value.into_owned()).is_some()
        {
            return None;
        }
    }
    let state = state?;
    if !state_matches(&state, expected_state) {
        return None;
    }
    if issuer
        .as_deref()
        .is_some_and(|issuer| issuer != expected_issuer)
        || require_iss && issuer.is_none()
    {
        return None;
    }
    match (code, error) {
        (Some(code), None) => Some(Callback::Code(code)),
        (None, Some(_)) => Some(Callback::Denied),
        _ => None,
    }
}

#[allow(deprecated)] // ring exposes this constant-time verifier under its legacy module name.
fn state_matches(received: &str, expected: &CsrfToken) -> bool {
    let received = digest(&SHA256, received.as_bytes());
    let expected = digest(&SHA256, expected.secret().as_bytes());
    ring::constant_time::verify_slices_are_equal(received.as_ref(), expected.as_ref()).is_ok()
}

async fn reply(peer: &mut TcpStream, valid: bool) {
    let (status, body) = if valid {
        ("200 OK", "Response received. Return to Clew.")
    } else {
        (
            "400 Bad Request",
            "This response could not be accepted. Return to Clew.",
        )
    };
    let reply = format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Length: {}\r\nCache-Control: no-store\r\nReferrer-Policy: no-referrer\r\nConnection: close\r\n\r\n{body}",
        body.len(),
    );
    let _ = tokio::time::timeout(PEER_TIMEOUT, async {
        peer.write_all(reply.as_bytes()).await?;
        peer.shutdown().await
    })
    .await;
}
