//! Explicit on-device setup diagnostics for the official Google Workspace CLI.
//! This module never starts login, reads a token file, or calls a Workspace data API.
use clew::{
    TurnCancellation,
    mcp::{McpGuidedCliReceipt, guided_cli_probe},
    permissions::EffectivePermissions,
    plugins::PluginOptions,
};
use serde::Serialize;
use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
};

const DRIVE_READ: &str = "https://www.googleapis.com/auth/drive.readonly";
const GMAIL_READ: &str = "https://www.googleapis.com/auth/gmail.readonly";
const GMAIL_MESSAGE_READ_SCOPES: &[&str] = &[
    "https://www.googleapis.com/auth/gmail.messages.readonly",
    "https://www.googleapis.com/auth/gmail.messages",
];
const DRIVE_FILE: &str = "https://www.googleapis.com/auth/drive.file";
const DRIVE_FULL: &str = "https://www.googleapis.com/auth/drive";
const GMAIL_COMPOSE: &str = "https://www.googleapis.com/auth/gmail.compose";
const GMAIL_MODIFY: &str = "https://www.googleapis.com/auth/gmail.modify";
const GMAIL_FULL: &str = "https://mail.google.com/";
const GMAIL_SEND: &str = "https://www.googleapis.com/auth/gmail.send";
const GMAIL_DRAFT_SCOPES: &[&str] = &[
    "https://www.googleapis.com/auth/gmail.drafts",
    "https://www.googleapis.com/auth/gmail.drafts.create",
];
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

pub(crate) fn login_command(options: &PluginOptions) -> &'static str {
    match options.workspace_services() {
        (true, false) => "gwscli auth login drive",
        (false, true) => "gwscli auth login gmail",
        (true, true) => "gwscli auth login drive gmail",
        // Invalid / edited configuration must never show "auth login" alone,
        // since the official CLI interprets that as authorizing all services.
        (false, false) => "",
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
enum WriteState {
    Disabled,
    ReadOnly,
    Writable,
    Recheck,
    ScopeInsufficient,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct WorkspaceWriteState {
    drive: WriteState,
    gmail: WriteState,
}

pub(crate) fn write_state(
    options: &PluginOptions,
    current_receipt: Option<&McpGuidedCliReceipt>,
) -> WorkspaceWriteState {
    let state = |service, requested, proof| match (service, requested, proof) {
        (false, _, _) => WriteState::Disabled,
        (true, false, _) => WriteState::ReadOnly,
        (true, true, None) => WriteState::Recheck,
        (true, true, Some(false)) => WriteState::ScopeInsufficient,
        (true, true, Some(true)) => WriteState::Writable,
    };
    WorkspaceWriteState {
        drive: state(
            options.drive_enabled(),
            options.drive_write_requested(),
            current_receipt.and_then(|receipt| receipt.can_drive_write),
        ),
        gmail: state(
            options.gmail_enabled(),
            options.gmail_write_requested(),
            current_receipt.and_then(|receipt| receipt.can_gmail_write),
        ),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct WriteProof {
    drive: bool,
    gmail: bool,
}

impl WriteProof {
    fn from_scopes(scopes: &BTreeSet<&str>) -> Self {
        // These are the scope alternatives advertised by gwscli for the
        // allowlisted create/upload and draft/send/reply commands. Privilege
        // for a single Gmail command is not enough for the whole write set.
        Self {
            drive: scopes.contains(DRIVE_FILE) || scopes.contains(DRIVE_FULL),
            gmail: [GMAIL_COMPOSE, GMAIL_MODIFY, GMAIL_FULL]
                .iter()
                .any(|scope| scopes.contains(scope))
                || (scopes.contains(GMAIL_SEND)
                    && GMAIL_DRAFT_SCOPES
                        .iter()
                        .any(|scope| scopes.contains(scope))),
        }
    }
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

/// Local CLI discovery only uses the host's installation paths, never package
/// paths or renderer-supplied commands. Check aliases and final targets.
pub(crate) fn is_cli_install_path(
    candidate: &Path,
    canonical: &Path,
    excluded_repos: &[PathBuf],
    data_root: &Path,
) -> bool {
    fn under(path: &Path, root: &Path) -> bool {
        #[cfg(windows)]
        let (path, root) = (dunce::simplified(path), dunce::simplified(root));
        path.starts_with(root)
    }
    ![candidate, canonical].iter().any(|path| {
        under(path, data_root)
            || excluded_repos
                .iter()
                .any(|repo| repo.is_absolute() && under(path, repo))
    })
}

fn find_cli(excluded_repos: &[PathBuf], data_root: &Path) -> Option<McpGuidedCliReceipt> {
    user_cli_candidates().into_iter().find_map(|candidate| {
        #[cfg(windows)]
        let canonical = dunce::canonicalize(&candidate).ok()?;
        #[cfg(not(windows))]
        let canonical = std::fs::canonicalize(&candidate).ok()?;
        // Resolve only user-installed native executables; never run a gws/Node/npm shim.
        if !is_cli_install_path(&candidate, &canonical, excluded_repos, data_root) {
            return None;
        }
        McpGuidedCliReceipt::inspect(&canonical).ok()
    })
}

pub(crate) async fn inspect(
    excluded_repos: &[PathBuf],
    data_root: &Path,
    options: &PluginOptions,
    permissions: &EffectivePermissions,
) -> (State, Option<McpGuidedCliReceipt>) {
    let Some(mut receipt) = find_cli(excluded_repos, data_root) else {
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
    let (state, proof) = status(&data.stdout, options);
    if !data.success && state != State::NeedsAuthorization {
        return (State::Unavailable, None);
    }
    let Some(proof) = proof else {
        return (state, None);
    };
    let current = McpGuidedCliReceipt::local_auth_fingerprint().ok();
    if auth_before.is_none() || current != auth_before {
        // Never attach the scope result to an authorization the user may have
        // changed while the external CLI was inspecting it.
        return (State::NeedsAuthorization, None);
    }
    receipt.auth_fingerprint = current;
    receipt.can_drive_write = Some(proof.drive);
    receipt.can_gmail_write = Some(proof.gmail);
    (State::Ready, Some(receipt))
}

fn status(data: &[u8], options: &PluginOptions) -> (State, Option<WriteProof>) {
    if let Some(scopes) = granted_scopes(data) {
        if scopes.is_empty() {
            return (State::NeedsAuthorization, None);
        }
        // drive.file limits reads to files the app already has access to;
        // that alone is not evidence of the Workspace connector's Drive read scope.
        let read_drive = scopes.contains(DRIVE_READ) || scopes.contains(DRIVE_FULL);
        let read_gmail = [GMAIL_READ, GMAIL_MODIFY, GMAIL_FULL]
            .iter()
            .chain(GMAIL_MESSAGE_READ_SCOPES)
            .any(|scope| scopes.contains(scope));
        if (options.drive_enabled() && !read_drive) || (options.gmail_enabled() && !read_gmail) {
            return (State::ScopeInsufficient, None);
        }
        return (State::Ready, Some(WriteProof::from_scopes(&scopes)));
    }
    let Ok(text) = std::str::from_utf8(data) else {
        return (State::Unavailable, None);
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
        (State::NeedsAuthorization, None)
    } else {
        (State::Unavailable, None)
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
        if is_scope || matches!(text, "openid" | "profile" | "email" | GMAIL_FULL) {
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
    fn global_cli_candidates_still_exclude_project_and_plugin_paths() {
        let scratch = tempfile::tempdir().unwrap();
        let base = scratch.path().canonicalize().unwrap();
        let repo = base.join("repo");
        let root = base.join("data");
        let installed = base.join("bin/gh");
        std::fs::create_dir(&repo).unwrap();
        let excluded = [base.join("other-project"), repo.clone()];
        let plugin_path = root.join("plugins/gh");
        assert!(is_cli_install_path(
            &installed, &installed, &excluded, &root
        ));
        assert!(!is_cli_install_path(&installed, &plugin_path, &[], &root));
        assert!(!is_cli_install_path(&plugin_path, &installed, &[], &root));
        assert!(!is_cli_install_path(
            &installed,
            &repo.join("gh"),
            &excluded,
            &root
        ));
        assert!(!is_cli_install_path(
            &repo.join("gh"),
            &installed,
            &excluded,
            &root
        ));
    }

    fn report(scopes: &[&str]) -> String {
        format!("Granted the following scopes:\n{}", scopes.join("\n"))
    }

    #[test]
    fn selected_services_determine_login_command_and_read_setup() {
        let drive = PluginOptions {
            gmail: Some(false),
            ..Default::default()
        };
        let gmail = PluginOptions {
            drive: Some(false),
            ..Default::default()
        };
        let both = PluginOptions::default();
        assert_eq!(login_command(&drive), "gwscli auth login drive");
        assert_eq!(login_command(&gmail), "gwscli auth login gmail");
        assert_eq!(login_command(&both), "gwscli auth login drive gmail");
        assert_eq!(
            login_command(&PluginOptions {
                drive: Some(false),
                gmail: Some(false),
                ..Default::default()
            }),
            ""
        );
        for gmail_scope in [GMAIL_MODIFY, GMAIL_FULL]
            .iter()
            .chain(GMAIL_MESSAGE_READ_SCOPES)
        {
            let granted = report(&[DRIVE_FULL, gmail_scope]);
            assert_eq!(status(granted.as_bytes(), &both).0, State::Ready);
        }
        let cached = report(&[DRIVE_READ]);
        assert_eq!(status(cached.as_bytes(), &drive).0, State::Ready);
        assert_eq!(status(cached.as_bytes(), &both).0, State::ScopeInsufficient);
        let read_both = report(&[DRIVE_READ, GMAIL_READ]);
        assert_eq!(
            status(read_both.as_bytes(), &both),
            (
                State::Ready,
                Some(WriteProof {
                    drive: false,
                    gmail: false
                })
            )
        );
        let metadata = report(&["https://www.googleapis.com/auth/drive.metadata.readonly"]);
        assert_eq!(
            status(metadata.as_bytes(), &drive).0,
            State::ScopeInsufficient
        );
        assert_eq!(
            status(report(&[DRIVE_FILE]).as_bytes(), &drive).0,
            State::ScopeInsufficient
        );
        assert_eq!(
            status(
                format!("not logged in, run auth login for {DRIVE_READ}").as_bytes(),
                &drive
            ),
            (State::NeedsAuthorization, None)
        );
        assert_eq!(
            status(
                format!("Profile {DRIVE_READ}\nerror on input").as_bytes(),
                &drive
            ),
            (State::Unavailable, None)
        );
    }

    #[test]
    fn writes_require_only_recognized_complete_scope_proof_and_never_take_away_reads() {
        let wants = PluginOptions {
            drive_write: Some(true),
            gmail_write: Some(true),
            ..Default::default()
        };
        let old = [DRIVE_READ, GMAIL_READ];
        let success = |additional: &[&str]| {
            let mut scopes = old.to_vec();
            scopes.extend_from_slice(additional);
            let (state, proof) = status(report(&scopes).as_bytes(), &wants);
            assert_eq!(state, State::Ready);
            proof.unwrap()
        };
        assert_eq!(
            success(&[]),
            WriteProof {
                drive: false,
                gmail: false
            }
        );
        assert_eq!(
            success(&[DRIVE_FILE]),
            WriteProof {
                drive: true,
                gmail: false
            }
        );
        assert_eq!(
            success(&[GMAIL_COMPOSE]),
            WriteProof {
                drive: false,
                gmail: true
            }
        );
        assert_eq!(
            success(&[DRIVE_FULL, GMAIL_MODIFY]),
            WriteProof {
                drive: true,
                gmail: true
            }
        );
        assert_eq!(
            success(&[GMAIL_FULL]),
            WriteProof {
                drive: false,
                gmail: true
            }
        );
        assert_eq!(
            success(&[GMAIL_SEND]),
            WriteProof {
                drive: false,
                gmail: false
            }
        );
        assert_eq!(
            success(&[GMAIL_DRAFT_SCOPES[0]]),
            WriteProof {
                drive: false,
                gmail: false
            }
        );
        assert_eq!(
            success(&[GMAIL_DRAFT_SCOPES[1], GMAIL_SEND]),
            WriteProof {
                drive: false,
                gmail: true
            }
        );
        assert_eq!(
            success(&[
                "https://www.googleapis.com/auth/drive.appdata",
                "https://www.googleapis.com/auth/gmail.compose.extra"
            ]),
            WriteProof {
                drive: false,
                gmail: false
            }
        );
        let advice = format!("{}\nAccount: fixture\n{DRIVE_FULL}", report(&old));
        assert_eq!(
            status(advice.as_bytes(), &wants).1,
            Some(WriteProof {
                drive: false,
                gmail: false
            })
        );
    }
}
