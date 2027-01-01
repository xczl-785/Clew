use super::*;
use serde_json::Value;
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Identity {
    pub issuer: String,
    pub subject: String,
    pub email: Option<String>,
}
pub(super) fn verify(
    token: &str,
    jwks: &Value,
    client: &str,
    nonce: Option<&str>,
    now: u64,
    bound_subject: Option<&str>,
) -> Result<Identity, SiwcAuthError> {
    use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD as B64};
    let fail = || error(AuthErrorKind::Oidc);
    let parts: Vec<_> = token.split('.').collect();
    if parts.len() != 3 || token.len() > 128 * 1024 {
        return Err(fail());
    }
    let header: Value =
        serde_json::from_slice(&B64.decode(parts[0]).map_err(|_| fail())?).map_err(|_| fail())?;
    if header["alg"] != "RS256" || header.get("crit").is_some() {
        return Err(fail());
    }
    let kid = header["kid"]
        .as_str()
        .filter(|s| !s.is_empty())
        .ok_or_else(fail)?;
    let keys = jwks["keys"].as_array().ok_or_else(fail)?;
    let matches: Vec<_> = keys.iter().filter(|k| k["kid"] == kid).collect();
    if matches.len() != 1 {
        // A missing/ambiguous issuer key does not establish an invalid
        // signature. Retain the grant and retry JWKS on a later request.
        return Err(error(AuthErrorKind::Network));
    }
    let key = matches[0];
    if key["kty"] != "RSA"
        || key.get("use").is_some_and(|v| v != "sig")
        || key.get("alg").is_some_and(|v| v != "RS256")
    {
        return Err(fail());
    }
    let modulus = B64
        .decode(key["n"].as_str().ok_or_else(fail)?)
        .map_err(|_| fail())?;
    let exponent = B64
        .decode(key["e"].as_str().ok_or_else(fail)?)
        .map_err(|_| fail())?;
    let signature = B64.decode(parts[2]).map_err(|_| fail())?;
    let signed = format!("{}.{}", parts[0], parts[1]);
    ring::signature::RsaPublicKeyComponents {
        n: modulus.as_slice(),
        e: exponent.as_slice(),
    }
    .verify(
        &ring::signature::RSA_PKCS1_2048_8192_SHA256,
        signed.as_bytes(),
        &signature,
    )
    .map_err(|_| fail())?;
    let claims: Value =
        serde_json::from_slice(&B64.decode(parts[1]).map_err(|_| fail())?).map_err(|_| fail())?;
    let audience = claims["aud"].as_str().is_some_and(|s| s == client)
        || claims["aud"]
            .as_array()
            .is_some_and(|a| a.iter().any(|v| v == client) && a.iter().all(Value::is_string));
    if claims["iss"] != ISSUER
        || !audience
        || nonce.is_some_and(|n| claims["nonce"] != n)
        || claims.get("azp").is_some_and(|v| v != client)
        || claims["aud"]
            .as_array()
            .is_some_and(|a| a.len() > 1 && claims["azp"] != client)
    {
        return Err(fail());
    }
    let subject = claims["sub"]
        .as_str()
        .filter(|s| !s.is_empty())
        .ok_or_else(fail)?
        .to_owned();
    if bound_subject.is_some_and(|bound| bound != subject.as_str()) {
        return Err(error(AuthErrorKind::AccountMismatch));
    }
    // Distinguish bad claims from a correctly signed/bound but time-invalid
    // receipt. The latter must not destroy a newly rotated refresh token.
    let exp = claims["exp"].as_u64().ok_or_else(fail)?;
    let mut not_yet_valid = false;
    for claim in ["nbf", "iat"] {
        if let Some(value) = claims.get(claim) {
            let timestamp = value.as_u64().ok_or_else(fail)?;
            not_yet_valid |= timestamp > now.saturating_add(180);
        }
    }
    if not_yet_valid {
        return Err(error(AuthErrorKind::IdentityNotYetValid));
    }
    if exp.saturating_add(60) <= now {
        return Err(error(AuthErrorKind::IdentityExpired));
    }
    Ok(Identity {
        issuer: ISSUER.to_owned(),
        subject,
        email: claims["email"].as_str().map(str::to_owned),
    })
}

// This is only a cache lookup hint. `verify` still checks the signed token fully.
pub(super) fn has_key(token: &str, jwks: &Value) -> bool {
    let header = token
        .split('.')
        .next()
        .and_then(|part| B64.decode(part).ok())
        .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok());
    let Some(kid) = header.as_ref().and_then(|h| h["kid"].as_str()) else {
        return false;
    };
    jwks["keys"]
        .as_array()
        .is_some_and(|keys| keys.iter().any(|key| key["kid"] == kid))
}
