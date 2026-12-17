//! Explicit on-device setup diagnostics for the official Google Workspace CLI.
//! This module never starts login, reads a token file, or calls a Workspace data API.
use clew::{
    RepositoryBinding, TurnCancellation,
    mcp::{McpGuidedCliReceipt, guided_cli_probe},
    permissions::EffectivePermissions,
    plugins::PluginOptions,
};
use serde::Serialize;
use std::{collections::BTreeSet, path::PathBuf};

const DRIVE_READ: &str = "https://www.googleapis.com/auth/drive.readonly";
const GMAIL_READ: &str = "https://www.googleapis.com/auth/gmail.readonly";
pub(crate) const INSTALL_URL: &str =
    "https://developers.google.com/workspace/guides/workspace-cli#manual-install";
pub(crate) const SETUP_URL: &str =
    "https://developers.google.com/workspace/guides/workspace-cli#personal-mode";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum State {
    NotChecked,
    CliMissing,
    NeedsAuthorization,
    ScopeInsufficient,
    Ready,
    Unavailable,
}

pub(crate) fn login_command(options: &PluginOptions) -> String {
    let mut cmd = "gwscli auth login".to_owned();
    if options.drive_enabled() {
        cmd.push_str(" drive");
    }
    if options.gmail_enabled() {
        cmd.push_str(" gmail");
    }
    cmd.push_str(" --bundle=readonly");
    cmd
}

fn user_cli_candidates() -> Vec<PathBuf> {
    let mut paths: Vec<_> = std::env::var_os("PATH")
        .as_ref()
        .map(|raw| std::env::split_paths(raw).collect())
        .unwrap_or_default();
    if let Some(home) =
        std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(PathBuf::from)
    {
        paths.push(home.join("bin"));
        if !cfg!(windows) {
            paths.push(home.join(".local").join("bin"));
        }
    }
    if cfg!(target_os = "macos") {
        paths.extend([
            PathBuf::from("/opt/homebrew/bin"),
            PathBuf::from("/usr/local/bin"),
        ]);
    }
    paths.retain(|p| p.is_absolute());
    let name = if cfg!(windows) {
        "gwscli.exe"
    } else {
        "gwscli"
    };
    paths.into_iter().map(|p| p.join(name)).collect()
}

fn find_cli(repo: &RepositoryBinding) -> Option<McpGuidedCliReceipt> {
    user_cli_candidates()
        .into_iter()
        .filter(|candidate| !candidate.starts_with(repo.root()))
        .find_map(|candidate| {
            #[cfg(windows)]
            let canonical = dunce::canonicalize(&candidate).ok()?;
            #[cfg(not(windows))]
            let canonical = std::fs::canonicalize(&candidate).ok()?;
            // Resolve only user-installed native executables; never run a gws/Node/npm shim.
            if canonical.starts_with(repo.root()) {
                return None;
            }
            McpGuidedCliReceipt::inspect(&canonical).ok()
        })
}

pub(crate) async fn inspect(
    repo: &RepositoryBinding,
    options: &PluginOptions,
    permissions: &EffectivePermissions,
) -> (State, Option<McpGuidedCliReceipt>) {
    let Some(mut receipt) = find_cli(repo) else {
        return (State::CliMissing, None);
    };
    let auth_before = McpGuidedCliReceipt::local_auth_fingerprint().ok();
    let cancel = TurnCancellation::new();
    let Ok(version) = guided_cli_probe(&receipt, permissions, &["version"], &cancel).await else {
        return (State::Unavailable, None);
    };
    if !version.success || !version.stdout.iter().any(u8::is_ascii_digit) {
        return (State::Unavailable, None);
    }
    let Ok(data) = guided_cli_probe(&receipt, permissions, &["auth", "status"], &cancel).await
    else {
        // The helper distinguishes launch/timeout from a credential/status result
        // when its process completed; absent local authorization is not a risk override.
        return (State::Unavailable, None);
    };
    let state = if data.success {
        status(&data.stdout, options)
    } else if status(&data.stdout, options) == State::NeedsAuthorization {
        State::NeedsAuthorization
    } else {
        State::Unavailable
    };
    if state != State::Ready {
        return (state, None);
    }
    let current = McpGuidedCliReceipt::local_auth_fingerprint().ok();
    if auth_before.is_none() || current != auth_before {
        // Never attach the scope result to an authorization the user may have
        // changed while the external CLI was inspecting it.
        return (State::NeedsAuthorization, None);
    }
    receipt.auth_fingerprint = current;
    (State::Ready, Some(receipt))
}

fn status(data: &[u8], options: &PluginOptions) -> State {
    if let Some(scopes) = granted_scopes(data) {
        if scopes.is_empty() {
            return State::NeedsAuthorization;
        }
        if (options.drive_enabled() && !scopes.contains(DRIVE_READ))
            || (options.gmail_enabled() && !scopes.contains(GMAIL_READ))
        {
            return State::ScopeInsufficient;
        }
        return State::Ready;
    }
    let Ok(text) = std::str::from_utf8(data) else {
        return State::Unavailable;
    };
    if text.lines().any(|line| {
        let line = line.trim().to_ascii_lowercase();
        [
            "not logged in",
            "not authenticated",
            "no cached",
            "no token",
            "no oauth token",
            "no access token",
            "no credentials",
            "not signed in",
            "auth setup",
        ]
        .iter()
        .any(|marker| line.contains(marker))
    }) {
        State::NeedsAuthorization
    } else {
        State::Unavailable
    }
}

// gwscli prints a labeled scope list. Treat unrelated profile lines, arbitrary
// URIs, output shape changes, and advice mentioning a scope as no positive proof.
fn granted_scopes(data: &[u8]) -> Option<BTreeSet<&str>> {
    let text = std::str::from_utf8(data).ok()?;
    let mut section = false;
    let mut scopes = BTreeSet::new();
    let mut seen = false;
    for line in text.lines() {
        let text = line.trim();
        if matches!(text, "Granted the following scopes:" | "Granted scopes:") {
            section = true;
            seen = true;
            continue;
        }
        if !section || text.is_empty() {
            continue;
        }
        let text = text.trim_start_matches(['-', '*', '•']).trim();
        let is_scope = text.starts_with("https://www.googleapis.com/auth/")
            && text
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b":/._-".contains(&b));
        if is_scope || matches!(text, "openid" | "profile" | "email") {
            scopes.insert(text);
        } else {
            section = false;
        }
    }
    seen.then_some(scopes)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_auth_scopes_and_selected_service_never_expand_local_permissions() {
        let drive = PluginOptions {
            gmail: Some(false),
            ..Default::default()
        };
        let both = PluginOptions::default();
        let cached = "OAuth account available\nGranted the following scopes:\n  - https://www.googleapis.com/auth/drive.readonly\nAccount: local fixture";
        assert_eq!(status(cached.as_bytes(), &drive), State::Ready);
        assert_eq!(status(cached.as_bytes(), &both), State::ScopeInsufficient);
        let read_both = "Granted the following scopes:\n  https://www.googleapis.com/auth/drive.readonly\n  https://www.googleapis.com/auth/gmail.readonly";
        assert_eq!(status(read_both.as_bytes(), &both), State::Ready);
        let metadata = "Granted the following scopes:\n https://www.googleapis.com/auth/drive.metadata.readonly";
        assert_eq!(
            status(metadata.as_bytes(), &drive),
            State::ScopeInsufficient
        );
        let write = "Granted the following scopes:\n https://www.googleapis.com/auth/drive.file";
        assert_eq!(status(write.as_bytes(), &drive), State::ScopeInsufficient);
        assert_eq!(
            status(
                format!("not logged in, run auth login for {DRIVE_READ}").as_bytes(),
                &drive
            ),
            State::NeedsAuthorization
        );
        let advice = format!("Profile {DRIVE_READ}\nerror on input");
        assert_eq!(status(advice.as_bytes(), &drive), State::Unavailable);
        assert_eq!(
            login_command(&drive),
            "gwscli auth login drive --bundle=readonly"
        );
        assert_eq!(
            login_command(&both),
            "gwscli auth login drive gmail --bundle=readonly"
        );
    }
}
