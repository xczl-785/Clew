//! Callback resources are owned by the attempt future; dropping/cancelling releases only our sockets.
use super::*;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
};
pub(super) struct Callback {
    pub client_id: String,
    pub code: String,
    pub verifier: String,
    pub nonce: String,
    pub redirect_uri: String,
}

async fn bind_callback(preferred_port: u16) -> Result<TcpListener, SiwcAuthError> {
    match TcpListener::bind(("127.0.0.1", preferred_port)).await {
        Ok(listener) => Ok(listener),
        Err(e) if e.kind() == std::io::ErrorKind::AddrInUse => TcpListener::bind("127.0.0.1:0")
            .await
            .map_err(|_| error(AuthErrorKind::Busy)),
        Err(_) => Err(error(AuthErrorKind::Busy)),
    }
}

pub(super) async fn authorize(
    d: &Discovery,
    host: &str,
    record: &Record,
    progress: impl Fn(LoginProgress) + Send + Sync,
    cancel: &LoginCancellation,
) -> Result<Callback, SiwcAuthError> {
    // Offline attempts get independent, already-bound sockets. Otherwise another
    // test can claim 1455 between cancellation and the release assertion.
    let preferred_port = if cfg!(test) { 0 } else { 1455 };
    let listener = bind_callback(preferred_port).await?;
    let redirect_uri = format!(
        "http://127.0.0.1:{}/auth/callback",
        listener
            .local_addr()
            .map_err(|_| error(AuthErrorKind::Callback))?
            .port()
    );
    let random = || -> Result<String, SiwcAuthError> {
        let mut b = [0; 32];
        entropy(&mut b)?;
        Ok(B64.encode(b))
    };
    let state = random()?;
    let nonce = random()?;
    let verifier = random()?;
    let challenge =
        B64.encode(ring::digest::digest(&ring::digest::SHA256, verifier.as_bytes()).as_ref());
    let mut url =
        url::Url::parse(&d.authorization_endpoint).map_err(|_| error(AuthErrorKind::Protocol))?;
    {
        let mut q = url.query_pairs_mut();
        q.extend_pairs([
            (
                "client_id",
                record
                    .client_id
                    .as_deref()
                    .unwrap_or("dynamic_agent_client"),
            ),
            ("ext_agent_host_id", host),
            ("response_type", "code"),
            ("redirect_uri", &redirect_uri),
            (
                "scope",
                "openid profile email offline_access resource.invoke chatgpt.tokens.use.direct",
            ),
            ("resource", RESOURCE),
            ("state", &state),
            ("nonce", &nonce),
            ("code_challenge_method", "S256"),
            ("code_challenge", &challenge),
        ]);
        if record.client_id.is_none() {
            q.append_pair("agent_name_hint", "CodebaseAgent");
        } else {
            if let Some(id) = record.tokens.as_ref().and_then(|t| t.id.as_deref()) {
                q.append_pair("id_token_hint", id);
            }
            if let Some(email) = record.identity.as_ref().and_then(|i| i.email.as_deref()) {
                q.append_pair("login_hint", email);
            }
            if record.status == ConnectionStatus::IdentityOnly {
                q.append_pair("prompt", "consent");
            }
        }
    }
    let opened = open_browser(url.as_str());
    progress(LoginProgress {
        url: url.into(),
        browser_opened: opened,
    });
    let deadline = tokio::time::Instant::now() + Duration::from_secs(300);
    loop {
        let (mut stream, _) = tokio::select! {biased;_=cancel.cancelled()=>return Err(error(AuthErrorKind::Cancelled)),_=tokio::time::sleep_until(deadline)=>return Err(error(AuthErrorKind::Callback)),r=listener.accept()=>r.map_err(|_|error(AuthErrorKind::Callback))?};
        let mut request = vec![];
        let read = async {
            let mut chunk = [0; 1024];
            while request.len() < 8192 {
                let n = stream
                    .read(&mut chunk)
                    .await
                    .map_err(|_| error(AuthErrorKind::Callback))?;
                if n == 0 {
                    break;
                }
                request.extend_from_slice(&chunk[..n]);
                if request.windows(4).any(|w| w == b"\r\n\r\n") {
                    break;
                }
            }
            Ok::<_, SiwcAuthError>(())
        };
        if tokio::time::timeout(Duration::from_secs(2), read)
            .await
            .is_err()
        {
            continue;
        }
        let parsed = std::str::from_utf8(&request)
            .ok()
            .and_then(|r| r.lines().next())
            .and_then(|r| r.strip_prefix("GET "))
            .and_then(|r| r.split_whitespace().next())
            .and_then(|p| url::Url::parse(&format!("http://127.0.0.1{p}")).ok());
        let Some(callback) = parsed else {
            respond(&mut stream, 400).await;
            continue;
        };
        if callback.path() != "/auth/callback" {
            respond(&mut stream, 404).await;
            continue;
        }
        let pairs: Vec<_> = callback.query_pairs().collect();
        if ["state", "code", "client_id", "error"]
            .iter()
            .any(|key| pairs.iter().filter(|(k, _)| k == key).count() > 1)
        {
            respond(&mut stream, 400).await;
            continue;
        }
        let get = |name: &str| {
            let values: Vec<_> = pairs
                .iter()
                .filter(|(k, _)| k == name)
                .map(|(_, v)| v.as_ref())
                .collect();
            if values.len() == 1 {
                Some(values[0])
            } else {
                None
            }
        };
        if get("state") != Some(state.as_str()) {
            respond(&mut stream, 400).await;
            continue;
        }
        if get("error").is_some() {
            respond(&mut stream, 400).await;
            return Err(error(AuthErrorKind::Callback));
        }
        let client = match (&record.client_id, get("client_id")) {
            (Some(id), None) => id.clone(),
            (Some(id), Some(received)) if id == received => id.clone(),
            (None, Some(received))
                if !received.trim().is_empty() && received != "dynamic_agent_client" =>
            {
                received.to_owned()
            }
            _ => {
                respond(&mut stream, 400).await;
                return Err(error(AuthErrorKind::Callback));
            }
        };
        let Some(code) = get("code")
            .filter(|c| !c.trim().is_empty())
            .map(str::to_owned)
        else {
            respond(&mut stream, 400).await;
            return Err(error(AuthErrorKind::Callback));
        };
        respond(&mut stream, 200).await;
        return Ok(Callback {
            client_id: client,
            code,
            verifier,
            nonce,
            redirect_uri,
        });
    }
}
async fn respond(stream: &mut tokio::net::TcpStream, status: u16) {
    let body = if status == 200 {
        "Authorization received. Return to CodebaseAgent to finish identity verification."
    } else {
        "This callback could not be accepted. Return to CodebaseAgent."
    };
    let response = format!(
        "HTTP/1.1 {status} {}\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\nCache-Control: no-store\r\n\r\n{body}",
        if status == 200 { "OK" } else { "Bad Request" },
        body.len()
    );
    let _ = tokio::time::timeout(Duration::from_secs(1), async {
        stream.write_all(response.as_bytes()).await?;
        stream.shutdown().await
    })
    .await;
}
fn open_browser(url: &str) -> bool {
    #[cfg(all(windows, not(test)))]
    {
        use std::os::windows::process::CommandExt;
        std::process::Command::new("rundll32.exe")
            .arg("url.dll,FileProtocolHandler")
            .arg(url)
            .creation_flags(0x08000000)
            .spawn()
            .is_ok()
    }
    #[cfg(any(not(windows), test))]
    {
        let _ = url;
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn siwc_callback_binding_allocates_independent_loopback_listeners() {
        let first = bind_callback(0).await.unwrap();
        let second = bind_callback(0).await.unwrap();
        let first_addr = first.local_addr().unwrap();
        let second_addr = second.local_addr().unwrap();
        assert!(first_addr.ip().is_loopback());
        assert_ne!(first_addr.port(), 0);
        assert_ne!(first_addr, second_addr);
    }

    #[tokio::test]
    async fn siwc_callback_binding_falls_back_without_closing_occupied_listener() {
        let occupied = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = occupied.local_addr().unwrap();
        let fallback = bind_callback(address.port()).await.unwrap();
        assert_ne!(fallback.local_addr().unwrap(), address);
        drop(fallback);
        let client = tokio::net::TcpStream::connect(address).await.unwrap();
        let (accepted, peer) = tokio::time::timeout(Duration::from_secs(3), occupied.accept())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(peer, client.local_addr().unwrap());
        drop(accepted);
    }
}
