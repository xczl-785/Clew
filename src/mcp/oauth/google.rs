//! Web clients supplied by the owner. All network destinations are fixed here.
use super::{callback, http};
use crate::mcp::GoogleBinding;
use oauth2::{CsrfToken, PkceCodeChallenge};
use reqwest::{Method, header};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use url::Url;

pub const CALLBACK: &str = "http://127.0.0.1:42863/api/handoff/google/callback";
const BASE: &str = "https://www.googleapis.com/auth/";
const TOKEN: &str = "https://oauth2.googleapis.com/token";
const ERROR: &str = "google_authorization_failed";
type Result<T> = std::result::Result<T, &'static str>;

#[derive(Clone, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Client {
    pub client_id: String,
    pub client_secret: String,
    #[serde(default)]
    pub desktop: bool,
}
#[derive(Serialize, Deserialize, Clone, PartialEq, Eq)]
pub struct Account {
    pub client: Client,
    pub grant: Option<Grant>,
}
#[derive(Serialize, Deserialize, Clone, PartialEq, Eq)]
pub struct Grant {
    pub binding: GoogleBinding,
    pub email: String,
    pub access: String,
    refresh: String,
    expires: u64,
}
impl Grant {
    pub fn fresh(&self) -> bool {
        self.expires > now() + 30
    }
}
fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
fn scopes(wanted: &GoogleBinding) -> String {
    [
        ("drive.readonly", wanted.drive),
        ("drive.file", wanted.drive && wanted.can_drive_write),
        ("gmail.readonly", wanted.gmail),
        ("gmail.compose", wanted.gmail && wanted.can_gmail_write),
    ]
    .into_iter()
    .filter(|(_, v)| *v)
    .map(|(s, _)| format!("{BASE}{s}"))
    .collect::<Vec<_>>()
    .join(" ")
}
fn permissions(raw: &str, id: String) -> GoogleBinding {
    let has = |s: &str| {
        raw.split_whitespace()
            .any(|v| v.strip_prefix(BASE) == Some(s))
    };
    let mail = has("gmail.modify")
        || raw
            .split_whitespace()
            .any(|s| s == "https://mail.google.com/");
    GoogleBinding {
        id,
        drive: has("drive.readonly") || has("drive"),
        gmail: has("gmail.readonly") || mail,
        can_drive_write: has("drive") || has("drive.file"),
        can_gmail_write: mail || has("gmail.compose"),
    }
}
async fn request(url: &str, token: Option<&str>, form: &[(&str, &str)]) -> Result<Value> {
    tokio::time::timeout(Duration::from_secs(15), async {
        let http = http::Http::new().map_err(|_| ERROR)?;
        let mut headers = header::HeaderMap::new();
        let method = if let Some(token) = token {
            let mut header =
                header::HeaderValue::from_str(&format!("Bearer {token}")).map_err(|_| ERROR)?;
            header.set_sensitive(true);
            headers.insert(header::AUTHORIZATION, header);
            Method::GET
        } else {
            headers.insert(
                header::CONTENT_TYPE,
                header::HeaderValue::from_static("application/x-www-form-urlencoded"),
            );
            Method::POST
        };
        let body = url::form_urlencoded::Serializer::new(String::new())
            .extend_pairs(form.iter().copied())
            .finish();
        let response = http
            .send(
                method,
                &http.endpoint(url).map_err(|_| ERROR)?,
                headers,
                body.into_bytes(),
            )
            .await
            .map_err(|_| ERROR)?;
        let status = response.status();
        let ok = status.is_success();
        let data: Value = serde_json::from_slice(&http::bytes(response).await.map_err(|_| ERROR)?)
            .map_err(|_| ERROR)?;
        if !ok {
            return Err(
                if status == reqwest::StatusCode::BAD_REQUEST && data["error"] == "invalid_grant" {
                    "google_grant_revoked"
                } else if data["error"] == "invalid_client" {
                    "google_invalid_client"
                } else if data["error"]["errors"][0]["reason"] == "accessNotConfigured"
                    || data["error"]["details"]
                        .as_array()
                        .is_some_and(|a| a.iter().any(|v| v["reason"] == "SERVICE_DISABLED"))
                {
                    "google_api_disabled"
                } else {
                    ERROR
                },
            );
        }
        Ok(data)
    })
    .await
    .map_err(|_| ERROR)?
}
fn field<'a>(v: &'a Value, k: &str) -> Result<&'a str> {
    v[k].as_str().filter(|s| !s.is_empty()).ok_or(ERROR)
}
fn expires(v: &Value) -> Result<u64> {
    v["expires_in"]
        .as_u64()
        .filter(|n| *n > 0)
        .and_then(|v| now().checked_add(v))
        .ok_or(ERROR)
}
pub async fn refresh(client: &Client, grant: &mut Grant) -> Result<()> {
    let v = request(
        TOKEN,
        None,
        &[
            ("client_id", &client.client_id),
            ("client_secret", &client.client_secret),
            ("refresh_token", &grant.refresh),
            ("grant_type", "refresh_token"),
        ],
    )
    .await?;
    if let Some(raw) = v["scope"].as_str() {
        let got = permissions(raw, String::new());
        if !covers(&got, &grant.binding) {
            return Err("google_grant_revoked");
        }
    }
    grant.access = field(&v, "access_token")?.into();
    grant.expires = expires(&v)?;
    if let Ok(new) = field(&v, "refresh_token") {
        grant.refresh = new.into()
    }
    Ok(())
}
fn covers(got: &GoogleBinding, want: &GoogleBinding) -> bool {
    (!want.drive || got.drive)
        && (!want.gmail || got.gmail)
        && (!want.can_drive_write || got.can_drive_write)
        && (!want.can_gmail_write || got.can_gmail_write)
}
async fn google_listener(desktop: bool) -> Result<callback::Listener> {
    google_listener_at(desktop, 42863).await
}
async fn google_listener_at(desktop: bool, port: u16) -> Result<callback::Listener> {
    let path = "/api/handoff/google/callback";
    match callback::Listener::bind_port(path.into(), port).await {
        Ok(listener) => Ok(listener),
        Err(_) if desktop => callback::Listener::bind_port(path.into(), 0)
            .await
            .map_err(|_| "google_callback_busy"),
        Err(_) => Err("google_callback_busy"),
    }
}

pub async fn authorize(
    client: Client,
    want: GoogleBinding,
    previous: Option<&str>,
    replace: bool,
    open: impl FnOnce(&str) -> Result<()>,
) -> Result<Account> {
    if !client.client_id.ends_with(".apps.googleusercontent.com")
        || client.client_id.len() > 512
        || client.client_secret.trim().is_empty()
        || client.client_secret.len() > 2048
        || !want.drive && !want.gmail
    {
        return Err("google_invalid_client");
    }
    let listener = google_listener(client.desktop).await?;
    let redirect = listener.redirect_uri().to_owned();
    let state = CsrfToken::new_random();
    let (challenge, verifier) = PkceCodeChallenge::new_random_sha256();
    let mut url = Url::parse("https://accounts.google.com/o/oauth2/v2/auth").unwrap();
    url.query_pairs_mut().extend_pairs([
        ("client_id", client.client_id.as_str()),
        ("redirect_uri", redirect.as_str()),
        ("response_type", "code"),
        ("scope", &scopes(&want)),
        ("state", state.secret()),
        ("code_challenge", challenge.as_str()),
        ("code_challenge_method", "S256"),
        ("access_type", "offline"),
        ("include_granted_scopes", "true"),
        ("prompt", "consent"),
    ]);
    http::Http::new()
        .map_err(|_| ERROR)?
        .check_browser_endpoint(&url)
        .await
        .map_err(|_| ERROR)?;
    open(url.as_str())?;
    let code = listener
        .wait(&state, "https://accounts.google.com", false)
        .await
        .map_err(|_| "oauth_cancelled")?;
    let v = request(
        TOKEN,
        None,
        &[
            ("client_id", &client.client_id),
            ("client_secret", &client.client_secret),
            ("code", code.secret()),
            ("code_verifier", verifier.secret()),
            ("grant_type", "authorization_code"),
            ("redirect_uri", redirect.as_str()),
        ],
    )
    .await?;
    finish(
        client,
        want,
        previous,
        replace,
        v,
        |endpoint, token| async move { request(endpoint, Some(&token), &[]).await },
    )
    .await
}
async fn finish<F: std::future::Future<Output = Result<Value>>>(
    client: Client,
    want: GoogleBinding,
    previous: Option<&str>,
    replace: bool,
    v: Value,
    mut profile: impl FnMut(&'static str, String) -> F,
) -> Result<Account> {
    let token = field(&v, "access_token")?;
    let mut binding = permissions(
        field(&v, "scope")?,
        CsrfToken::new_random().secret().to_owned(),
    );
    binding.drive &= want.drive;
    binding.gmail &= want.gmail;
    binding.can_drive_write &= want.drive;
    binding.can_gmail_write &= want.gmail;
    if replace && !covers(&binding, &want)
        || !(binding.drive
            || binding.gmail
            || binding.can_drive_write && want.can_drive_write
            || binding.can_gmail_write && want.can_gmail_write)
    {
        return Err("google_missing_scope");
    }
    let mut email = None::<String>;
    for (allowed, endpoint, path) in [
        (
            binding.gmail || binding.can_gmail_write,
            "https://gmail.googleapis.com/gmail/v1/users/me/profile",
            "/emailAddress",
        ),
        (
            binding.drive || binding.can_drive_write,
            "https://www.googleapis.com/drive/v3/about?fields=user(emailAddress)",
            "/user/emailAddress",
        ),
    ] {
        if allowed {
            let account = profile(endpoint, token.to_owned()).await?;
            let addr = account
                .pointer(path)
                .and_then(Value::as_str)
                .filter(|s| s.contains('@'))
                .ok_or(ERROR)?;
            if previous
                .or(email.as_deref())
                .is_some_and(|old| !old.eq_ignore_ascii_case(addr))
            {
                return Err("google_account_mismatch");
            }
            email = Some(addr.into());
        }
    }
    Ok(Account {
        client,
        grant: Some(Grant {
            binding,
            email: email.ok_or(ERROR)?,
            access: token.into(),
            refresh: field(&v, "refresh_token")
                .map_err(|_| "google_refresh_required")?
                .into(),
            expires: expires(&v)?,
        }),
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn google_callback_rejects_stale_state_and_redirects_without_code() {
        let listener = callback::Listener::bind_port("/api/handoff/google/callback".into(), 42863)
            .await
            .unwrap();
        assert_eq!(listener.redirect_uri(), CALLBACK);
        let state = CsrfToken::new("current".into());
        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        let browser = async {
            let stale = client
                .get(format!("{CALLBACK}?code=old&state=stale"))
                .send()
                .await
                .unwrap();
            assert_eq!(stale.status(), 400);
            let result = client
                .get(format!("{CALLBACK}?code=received&state=current"))
                .send()
                .await
                .unwrap();
            assert_eq!(result.url().as_str(), "http://127.0.0.1:42863/complete");
            assert_eq!(result.status(), 200);
        };
        let (_, result) = tokio::time::timeout(Duration::from_secs(5), async {
            tokio::join!(
                browser,
                listener.wait(&state, "https://accounts.google.com", false)
            )
        })
        .await
        .unwrap();
        assert_eq!(result.unwrap().secret(), "received");
    }
    #[tokio::test]
    async fn google_candidate_requires_all_requested_scopes_fresh_refresh_and_same_accounts() {
        use serde_json::json;
        let client = Client {
            client_id: "fixture".into(),
            client_secret: "secret".into(),
            desktop: false,
        };
        let mut want = GoogleBinding {
            drive: true,
            gmail: true,
            ..Default::default()
        };
        want.can_drive_write = true;
        let token = json!({"scope":scopes(&want),"access_token":"access","refresh_token":"fresh","expires_in":3600});
        let profile = |url: &'static str, access: String| async move {
            assert_eq!(access, "access");
            Ok(if url.contains("gmail") {
                json!({"emailAddress":"owner@example.invalid"})
            } else {
                json!({"user":{"emailAddress":"owner@example.invalid"}})
            })
        };
        let check = |candidate| {
            finish(
                client.clone(),
                want.clone(),
                Some("owner@example.invalid"),
                true,
                candidate,
                profile,
            )
        };
        let granted = check(token.clone()).await.unwrap();
        assert!(granted.grant.unwrap().binding.allows("create_file"));
        let mut partial = token.clone();
        partial["scope"] = json!(format!("{BASE}gmail.readonly"));
        assert_eq!(
            check(partial.clone()).await.err(),
            Some("google_missing_scope")
        );
        assert!(
            finish(client.clone(), want.clone(), None, false, partial, profile)
                .await
                .is_ok()
        );
        assert_eq!(
            finish(
                client.clone(),
                want.clone(),
                Some("other@example.invalid"),
                true,
                token.clone(),
                profile
            )
            .await
            .err(),
            Some("google_account_mismatch")
        );
        let mut missing = token;
        missing["refresh_token"] = Value::Null;
        assert_eq!(check(missing).await.err(), Some("google_refresh_required"));
    }
    #[test]
    fn partial_and_write_scopes_are_independent() {
        let read = permissions(&format!("{BASE}gmail.readonly"), "id".into());
        assert!(
            read.allows("get_thread")
                && read.allows("extract_attachment")
                && !read.allows("send_message")
                && !read.allows("search_files")
        );
        let mut want = read.clone();
        want.can_gmail_write = true;
        assert!(!covers(&read, &want));
        assert!(covers(&permissions(&scopes(&want), "id".into()), &want));
    }
}

#[cfg(test)]
#[tokio::test]
async fn desktop_callback_falls_back_but_web_preserves_registered_port() {
    let occupied = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = occupied.local_addr().unwrap().port();
    assert_eq!(
        google_listener_at(false, port).await.err(),
        Some("google_callback_busy")
    );
    let listener = google_listener_at(true, port).await.unwrap();
    let redirect = Url::parse(listener.redirect_uri()).unwrap();
    assert_eq!(redirect.host_str(), Some("127.0.0.1"));
    assert_ne!(redirect.port(), Some(port));
    assert_eq!(redirect.path(), "/api/handoff/google/callback");
}
