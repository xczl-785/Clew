//! Shared, platform-neutral child-process credential-name filtering.
//! Also compiled by the host shells; the helper repeats the check at launch.
pub fn allowed_environment_key(key: &str) -> bool {
    let key = key.to_ascii_uppercase();
    if key.is_empty() || !key.is_ascii() || key.contains(['=', '\0']) {
        return false;
    }
    // Credential-bearing keys are excluded, not ordinary system/developer state.
    // Startup hooks inject code before the authorized command and are not needed.
    !matches!(
        key.as_str(),
        "BASH_ENV" | "ENV" | "SSH_AUTH_SOCK" | "SSH_AGENT_PID"
    ) && !key.split('_').any(|part| {
        matches!(
            part,
            "TOKEN" | "SECRET" | "PASSWORD" | "PASSWD" | "CREDENTIAL" | "CREDENTIALS"
        )
    }) && !key.ends_with("API_KEY")
        && !key.ends_with("APIKEY")
        && !key.ends_with("ACCESS_KEY")
        && !key.ends_with("ACCESS_KEY_ID")
        && !key.ends_with("PRIVATE_KEY")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sensitive_keys_are_case_insensitive_without_hiding_developer_paths() {
        for key in [
            "OPENAI_API_KEY",
            "github_token",
            "AWS_SECRET_ACCESS_KEY",
            "AWS_ACCESS_KEY_ID",
            "AWS_SESSION_TOKEN",
            "MYSQL_PASSWORD",
            "SECRET",
            "APIKEY",
            "SSH_PRIVATE_KEY",
            "BASH_ENV",
            "SSH_AUTH_SOCK",
        ] {
            assert!(!allowed_environment_key(key), "{key}");
        }
        for key in [
            "COMSPEC",
            "USERNAME",
            "OneDrive",
            "CARGO_HOME",
            "RUSTUP_HOME",
            "GOPATH",
            "JAVA_HOME",
            "VIRTUAL_ENV",
            "TEMP",
            "TMP",
            "PATH",
            "HTTP_PROXY",
            "https_proxy",
            "NO_PROXY",
        ] {
            assert!(allowed_environment_key(key), "{key}");
        }
    }
}
