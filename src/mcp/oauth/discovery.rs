//! Strict discovery for MCP authorization (including 2026-07-28 registration metadata). No legacy endpoint
//! synthesis and no OAuth authorization from a model/tool payload.

use super::{
    OAuthBinding, OAuthError,
    http::{self, Http},
    tokens,
};
use reqwest::{
    Method, Response, StatusCode,
    header::{ACCEPT, CONTENT_TYPE, HeaderMap, HeaderValue, WWW_AUTHENTICATE},
};
use rmcp::model::{ClientJsonRpcMessage, RequestId};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::json;
use url::Url;

const MAX_CHALLENGE: usize = 8192;
const MAX_ISSUERS: usize = 8;
const DEFAULT_MEDIA: &str = "application/json, text/event-stream";

pub(super) struct Discovered {
    pub issuer: String,
    pub authorize: Url,
    pub token: Url,
    pub registration: Option<Url>,
    pub client_metadata_document_supported: bool,
    pub require_iss: bool,
    pub scopes: Vec<String>,
}

#[derive(Deserialize)]
struct ProtectedResource {
    resource: String,
    authorization_servers: Vec<String>,
    #[serde(rename = "scopes_supported")]
    _scopes_supported: Option<Vec<String>>,
    bearer_methods_supported: Option<Vec<String>>,
}

#[derive(Deserialize)]
struct AuthorizationMetadata {
    issuer: String,
    authorization_endpoint: String,
    token_endpoint: String,
    registration_endpoint: Option<String>,
    response_types_supported: Option<Vec<String>>,
    code_challenge_methods_supported: Option<Vec<String>>,
    token_endpoint_auth_methods_supported: Option<Vec<String>>,
    #[serde(default)]
    authorization_response_iss_parameter_supported: bool,
    #[serde(default)]
    client_id_metadata_document_supported: bool,
}

#[derive(Default)]
struct Challenge {
    bearer: bool,
    resource_metadata: Option<String>,
    scope: Option<String>,
    error: Option<String>,
}

pub(super) async fn discover(
    http: &Http,
    binding: &OAuthBinding,
    expected_issuer: Option<&str>,
) -> Result<Discovered, OAuthError> {
    let resource = http.endpoint(binding.resource())?;
    let challenge = challenge(http, &resource).await?;
    let (prm, resource_key): (ProtectedResource, &str) =
        if let Some(pointer) = challenge.resource_metadata {
            let url = http.endpoint(&pointer)?;
            let data = metadata(http, &url)
                .await?
                .ok_or(OAuthError::DiscoveryUnavailable)?;
            (data, binding.resource())
        } else {
            let mut locations = match resource.path() {
                "/" => vec!["/.well-known/oauth-protected-resource".to_owned()],
                path => vec![
                    format!("/.well-known/oauth-protected-resource{path}"),
                    "/.well-known/oauth-protected-resource".into(),
                ],
            };
            let mut discovered = None;
            for path in locations.drain(..) {
                let mut url = resource.clone();
                url.set_path(&path);
                url.set_query(None);
                if let Some(data) = metadata(http, &url).await? {
                    discovered = Some(data);
                    break;
                }
            }
            // A root location may carry this precise resource's metadata, but
            // adopting an origin-wide resource ID would widen the token audience.
            (
                discovered.ok_or(OAuthError::DiscoveryUnavailable)?,
                binding.resource(),
            )
        };
    if !same_resource(&prm.resource, resource_key)
        || prm.authorization_servers.is_empty()
        || prm.authorization_servers.len() > MAX_ISSUERS
        || prm
            .bearer_methods_supported
            .as_ref()
            .is_some_and(|methods| !methods.iter().any(|method| method == "header"))
    {
        return Err(OAuthError::InvalidResource);
    }
    let scopes = checked_scopes(match challenge.scope {
        Some(scopes) => scopes.split_ascii_whitespace().map(str::to_owned).collect(),
        None => Vec::new(),
    })?;
    let pin = expected_issuer.or(binding.config().issuer.as_deref());
    if pin.is_some_and(|pin| !prm.authorization_servers.iter().any(|issuer| issuer == pin)) {
        return Err(OAuthError::BindingChanged);
    }
    let mut last_error = OAuthError::DiscoveryUnavailable;
    for issuer in prm.authorization_servers {
        if pin.is_some_and(|pin| pin != issuer) {
            continue;
        }
        match discover_issuer(http, &issuer, &scopes).await {
            Ok(metadata) => return Ok(metadata),
            Err(err) if pin.is_none() => last_error = err,
            Err(err) => return Err(err),
        }
    }
    Err(last_error)
}

async fn challenge(http: &Http, resource: &Url) -> Result<Challenge, OAuthError> {
    // The only probe is a real initialize against the exact saved resource.
    // Some servers challenge their POST but return 405 to an optional GET.
    let init = ClientJsonRpcMessage::request(
        crate::mcp::connection::initialize_request(),
        RequestId::Number(1),
    );
    let mut headers = accept();
    headers.insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
    let response = http
        .send(
            Method::POST,
            resource,
            headers,
            serde_json::to_vec(&init).map_err(|_| OAuthError::InvalidConfiguration)?,
        )
        .await?;
    if response.status() == StatusCode::UNAUTHORIZED {
        let mut challenges = Vec::new();
        let mut size = 0usize;
        for header in response.headers().get_all(WWW_AUTHENTICATE).iter() {
            let Ok(value) = header.to_str() else { continue };
            size = size.saturating_add(value.len());
            if size > MAX_CHALLENGE {
                return Err(OAuthError::InvalidResource);
            }
            challenges.push(value);
        }
        return Ok(parse_header_lines(&challenges));
    }
    if response.status().is_success() {
        // An endpoint can accept anonymous initialization but still protect
        // some operations. Do not retain an unauthenticated probe session.
        let mut sessions = response.headers().get_all("mcp-session-id").iter();
        if let Some(session) = sessions.next().filter(|session| {
            !session.is_empty()
                && session.len() <= 256
                && session.as_bytes().iter().all(|b| (0x21..=0x7e).contains(b))
                && sessions.next().is_none()
        }) {
            let mut headers = accept();
            let mut session = session.clone();
            session.set_sensitive(true);
            headers.insert("mcp-session-id", session);
            headers.insert(
                "mcp-protocol-version",
                HeaderValue::from_static("2025-11-25"),
            );
            drop(response);
            let _ = http
                .send(Method::DELETE, resource, headers, Vec::new())
                .await;
        }
    }
    Ok(Challenge::default())
}

fn accept() -> HeaderMap {
    let mut headers = HeaderMap::new();
    headers.insert(ACCEPT, HeaderValue::from_static(DEFAULT_MEDIA));
    headers
}

async fn metadata<T: DeserializeOwned>(http: &Http, url: &Url) -> Result<Option<T>, OAuthError> {
    let mut headers = HeaderMap::new();
    headers.insert(ACCEPT, HeaderValue::from_static("application/json"));
    let response = http.send(Method::GET, url, headers, Vec::new()).await?;
    match response.status() {
        StatusCode::NOT_FOUND | StatusCode::METHOD_NOT_ALLOWED => Ok(None),
        StatusCode::OK if is_json(&response) => {
            serde_json::from_slice(&http::bytes(response).await?)
                .map(Some)
                .map_err(|_| OAuthError::InvalidResource)
        }
        _ => Ok(None),
    }
}

fn same_resource(left: &str, right: &str) -> bool {
    let normalized = |raw: &str| {
        Url::parse(raw).ok().map(|mut url| {
            let path = url.path().trim_end_matches('/').to_owned();
            url.set_path(if path.is_empty() { "/" } else { &path });
            url
        })
    };
    matches!((normalized(left), normalized(right)), (Some(a), Some(b)) if a == b)
}

fn is_json(response: &Response) -> bool {
    response
        .headers()
        .get(CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split(';').next())
        .is_some_and(|value| {
            let media = value.trim().to_ascii_lowercase();
            media == "application/json"
                || (media.starts_with("application/") && media.ends_with("+json"))
        })
}

fn auth_paths(issuer: &Url) -> Vec<String> {
    let path = issuer.path();
    if path == "/" {
        return vec![
            "/.well-known/oauth-authorization-server".into(),
            "/.well-known/openid-configuration".into(),
        ];
    }
    vec![
        format!("/.well-known/oauth-authorization-server{path}"),
        format!("/.well-known/openid-configuration{path}"),
        format!(
            "{}/.well-known/openid-configuration",
            path.trim_end_matches('/')
        ),
    ]
}

async fn discover_issuer(
    http: &Http,
    expected: &str,
    scopes: &[String],
) -> Result<Discovered, OAuthError> {
    let issuer = http.endpoint(expected)?;
    if issuer.query().is_some() {
        return Err(OAuthError::InvalidResource);
    }
    let mut found = None;
    for path in auth_paths(&issuer) {
        let mut url = issuer.clone();
        url.set_path(&path);
        if let Some(metadata) = metadata::<AuthorizationMetadata>(http, &url).await? {
            found = Some(metadata);
            break;
        }
    }
    let found = found.ok_or(OAuthError::DiscoveryUnavailable)?;
    if found.issuer != expected {
        return Err(OAuthError::BindingChanged);
    }
    if !found
        .code_challenge_methods_supported
        .as_ref()
        .is_some_and(|methods| methods.iter().any(|method| method == "S256"))
    {
        return Err(OAuthError::PkceUnsupported);
    }
    if found
        .response_types_supported
        .as_ref()
        .is_some_and(|types| !types.iter().any(|ty| ty == "code"))
        || found
            .token_endpoint_auth_methods_supported
            .as_ref()
            .is_some_and(|methods| !methods.iter().any(|method| method == "none"))
    {
        return Err(OAuthError::ClientRegistrationUnsupported);
    }
    let authorize = http.endpoint(&found.authorization_endpoint)?;
    if authorize.query_pairs().any(|(key, _)| {
        matches!(
            &*key,
            "client_id"
                | "redirect_uri"
                | "response_type"
                | "scope"
                | "resource"
                | "state"
                | "code_challenge"
                | "code_challenge_method"
        )
    }) {
        return Err(OAuthError::InvalidResource);
    }
    let token = http.endpoint(&found.token_endpoint)?;
    let registration = found
        .registration_endpoint
        .as_deref()
        .map(|url| http.endpoint(url))
        .transpose()?;
    let require_iss = found.authorization_response_iss_parameter_supported;
    Ok(Discovered {
        issuer: found.issuer,
        authorize,
        token,
        registration,
        client_metadata_document_supported: found.client_id_metadata_document_supported,
        require_iss,
        scopes: scopes.to_vec(),
    })
}

pub(super) async fn register(
    http: &Http,
    meta: &Discovered,
    redirect: &str,
) -> Result<String, OAuthError> {
    let endpoint = meta
        .registration
        .as_ref()
        .ok_or(OAuthError::ClientRegistrationUnsupported)?;
    let mut document = json!({
        "client_name": "Clew",
        "application_type": "native",
        "redirect_uris": [redirect],
        "grant_types": ["authorization_code", "refresh_token"],
        "response_types": ["code"],
        "token_endpoint_auth_method": "none"
    });
    if !meta.scopes.is_empty() {
        document["scope"] = meta.scopes.join(" ").into();
    }
    let mut headers = HeaderMap::new();
    headers.insert(ACCEPT, HeaderValue::from_static("application/json"));
    headers.insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
    let response = http
        .send(
            Method::POST,
            endpoint,
            headers,
            serde_json::to_vec(&document).map_err(|_| OAuthError::RegistrationFailed)?,
        )
        .await
        .map_err(|error| error.during_stage(OAuthError::RegistrationFailed))?;
    if !matches!(response.status(), StatusCode::CREATED | StatusCode::OK) || !is_json(&response) {
        return Err(OAuthError::RegistrationFailed);
    }
    #[derive(Deserialize)]
    struct Registered {
        client_id: String,
        client_secret: Option<String>,
        redirect_uris: Option<Vec<String>>,
        token_endpoint_auth_method: Option<String>,
    }
    let registered: Registered = serde_json::from_slice(
        &http::bytes(response)
            .await
            .map_err(|_| OAuthError::RegistrationFailed)?,
    )
    .map_err(|_| OAuthError::RegistrationFailed)?;
    if !tokens::valid_client(&registered.client_id)
        || registered
            .client_secret
            .is_some_and(|secret| !secret.is_empty())
        || registered
            .redirect_uris
            .as_ref()
            .is_some_and(|uris| !uris.iter().any(|uri| uri == redirect))
        || registered
            .token_endpoint_auth_method
            .as_deref()
            .is_some_and(|method| method != "none")
    {
        return Err(OAuthError::RegistrationFailed);
    }
    Ok(registered.client_id)
}

pub(super) fn checked_scopes(mut scopes: Vec<String>) -> Result<Vec<String>, OAuthError> {
    if scopes.len() > 1024
        || scopes.iter().any(|scope| {
            scope.is_empty()
                || scope.len() > 128
                || !scope
                    .bytes()
                    .all(|b| matches!(b, 0x21 | 0x23..=0x5b | 0x5d..=0x7e))
        })
    {
        return Err(OAuthError::InvalidResource);
    }
    scopes.sort_unstable();
    scopes.dedup();
    Ok(scopes)
}

fn parse_challenges(line: &str) -> Result<Challenge, OAuthError> {
    let mut challenge = Challenge::default();
    let mut start = 0;
    let mut quoted = false;
    let mut escaped = false;
    let mut bearer = false;
    let mut segment = |text: &str| -> Result<(), OAuthError> {
        let text = text.trim();
        if text.is_empty() {
            return Ok(());
        }
        let first = text
            .find(|ch: char| ch == '=' || ch.is_ascii_whitespace())
            .unwrap_or(text.len());
        let tail = text[first..].trim_start();
        let param = if tail.starts_with('=') {
            text
        } else {
            bearer = text[..first].eq_ignore_ascii_case("Bearer");
            challenge.bearer |= bearer;
            tail
        };
        if !bearer || param.is_empty() {
            return Ok(());
        }
        let Some((name, value)) = param.split_once('=') else {
            return Ok(());
        };
        let slot = match name.trim().to_ascii_lowercase().as_str() {
            "resource_metadata" => &mut challenge.resource_metadata,
            "scope" => &mut challenge.scope,
            "error" => &mut challenge.error,
            _ => return Ok(()),
        };
        let Some(value) = header_value(value.trim()) else {
            return Ok(());
        };
        if !value.is_empty() && slot.is_none() {
            *slot = Some(value);
        }
        Ok(())
    };
    for (index, ch) in line.char_indices() {
        if escaped {
            escaped = false;
        } else if quoted && ch == '\\' {
            escaped = true;
        } else if ch == '"' {
            quoted = !quoted;
        } else if !quoted && ch == ',' {
            segment(&line[start..index])?;
            start = index + 1;
        }
    }
    if quoted || escaped {
        return Ok(challenge);
    }
    segment(&line[start..])?;
    Ok(challenge)
}

fn parse_header_lines(lines: &[&str]) -> Challenge {
    let mut merged = Challenge::default();
    for line in lines {
        let Ok(next) = parse_challenges(line) else {
            continue;
        };
        merged.bearer |= next.bearer;
        if merged.resource_metadata.is_none() {
            merged.resource_metadata = next.resource_metadata;
        }
        if merged.scope.is_none() {
            merged.scope = next.scope;
        }
        if merged.error.is_none() {
            merged.error = next.error;
        }
    }
    merged
}

fn header_challenge(headers: &HeaderMap) -> Option<Challenge> {
    let mut size = 0;
    let mut challenges = Vec::new();
    for header in headers.get_all(WWW_AUTHENTICATE).iter() {
        let Ok(header) = header.to_str() else {
            continue;
        };
        size += header.len();
        if size > MAX_CHALLENGE {
            return None;
        }
        challenges.push(header);
    }
    Some(parse_header_lines(&challenges))
}

pub(in crate::mcp) fn has_bearer_challenge(headers: &HeaderMap) -> bool {
    header_challenge(headers).is_some_and(|challenge| challenge.bearer)
}

pub(in crate::mcp) fn insufficient_scope(headers: &HeaderMap) -> bool {
    header_challenge(headers)
        .is_some_and(|challenge| challenge.error.as_deref() == Some("insufficient_scope"))
}

fn header_value(value: &str) -> Option<String> {
    if !value.starts_with('"') {
        return (!value.contains(['"', '\\']) && !value.chars().any(char::is_whitespace))
            .then(|| value.to_owned());
    }
    let inner = value.strip_prefix('"')?.strip_suffix('"')?;
    let mut escaped = false;
    let mut output = String::new();
    for ch in inner.chars() {
        if escaped {
            if ch.is_control() {
                return None;
            }
            output.push(ch);
            escaped = false;
        } else if ch == '\\' {
            escaped = true;
        } else if ch == '"' || ch.is_control() {
            return None;
        } else {
            output.push(ch);
        }
    }
    (!escaped).then_some(output)
}

#[cfg(test)]
mod compatibility_tests {
    use super::*;
    #[test]
    fn challenges_ignore_non_ascii_and_duplicate_parameters_without_losing_bearer() {
        let mut headers = HeaderMap::new();
        headers.append(
            WWW_AUTHENTICATE,
            HeaderValue::from_bytes(b"Basic realm=\"\xff\"").unwrap(),
        );
        headers.append(
            WWW_AUTHENTICATE,
            HeaderValue::from_static("Basic realm=\"unterminated"),
        );
        headers.append(
            WWW_AUTHENTICATE,
            HeaderValue::from_static(
                "Bearer scope=\"read\", scope=\"write\", error=\"insufficient_scope\"",
            ),
        );
        let challenge = header_challenge(&headers).unwrap();
        assert!(challenge.bearer);
        assert_eq!(challenge.scope.as_deref(), Some("read"));
        assert!(insufficient_scope(&headers));
        assert!(parse_challenges("Basic realm=\"malformed").is_ok());
    }
    #[test]
    fn resource_normalizes_only_trailing_slash_and_default_port() {
        assert!(same_resource(
            "https://example.test:443/mcp/",
            "https://example.test/mcp"
        ));
        assert!(!same_resource(
            "https://example.test/mcp",
            "https://example.test/"
        ));
        assert!(!same_resource(
            "https://example.test/mcp?q=x",
            "https://example.test/mcp?q=y"
        ));
        assert!(checked_scopes((0..200).map(|n| format!("scope:{n}")).collect()).is_ok());
    }
}
