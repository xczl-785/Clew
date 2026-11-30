//! Shared MCP settings operations for local clients. Never starts a service.

use crate::app_config::ConfigFile;
use crate::config_store::{ConfigSnapshot, ConfigStore, ConfigStoreErrorKind};
use codebase_agent::approvals::ApprovalMode;
use codebase_agent::local_data_root::LocalDataRoot;
use codebase_agent::mcp::{
    McpProbeReport, McpServerConfig, McpSession, McpStdioConfig, McpTransport,
};
use codebase_agent::{RepositoryBinding, TurnCancellation};
use serde::{Deserialize, Serialize};
use url::Url;

#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Snapshot {
    pub version: String,
    pub servers: Vec<ServerSummary>,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ServerSummary {
    pub id: String,
    pub transport: &'static str,
    pub enabled: bool,
    pub enabled_tools: Vec<String>,
    /// Endpoint paths may be opaque or credential-bearing. An editor can keep
    /// the current destination or replace it explicitly; it does not echo it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub http_origin: Option<String>,
}

/// Write-only endpoint fields. Replacing a destination never carries forward
/// the previous tool selection or permission to start it.
#[derive(Deserialize)]
#[serde(
    tag = "transport",
    rename_all = "snake_case",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub(crate) enum Destination {
    StreamableHttp {
        url: String,
    },
    Stdio {
        command: String,
        #[serde(default)]
        args: Vec<String>,
        cwd: Option<String>,
        #[serde(default)]
        env_vars: Vec<String>,
    },
}

impl Destination {
    fn into_parts(self) -> (McpTransport, String) {
        match self {
            Self::StreamableHttp { url } => (McpTransport::StreamableHttp, url),
            Self::Stdio {
                command,
                args,
                cwd,
                env_vars,
            } => (
                McpTransport::Stdio(McpStdioConfig {
                    command,
                    args,
                    cwd,
                    env_vars,
                }),
                String::new(),
            ),
        }
    }
}

#[derive(Deserialize)]
#[serde(
    tag = "action",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub(crate) enum Edit {
    Add {
        id: String,
        destination: Destination,
    },
    Update {
        id: String,
        destination: Option<Destination>,
        enabled_tools: Option<Vec<String>>,
    },
    SetEnabled {
        id: String,
        enabled: bool,
    },
    Remove {
        id: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum EditError {
    Unreadable,
    InvalidConfiguration,
    InvalidEdit,
    VersionConflict,
    Busy,
    ProtectedPath,
    WriteFailed,
    AlreadyExists,
    NotFound,
    ToolsRequired,
    PolicyUnavailable,
}

impl EditError {
    pub(crate) fn code(self) -> &'static str {
        match self {
            Self::Unreadable => "settings_unavailable",
            Self::InvalidConfiguration => "invalid_configuration",
            Self::InvalidEdit => "invalid_mcp_edit",
            Self::VersionConflict => "version_conflict",
            Self::Busy => "busy",
            Self::ProtectedPath => "protected_path",
            Self::WriteFailed => "write_failed",
            Self::AlreadyExists => "mcp_server_exists",
            Self::NotFound => "mcp_server_not_found",
            Self::ToolsRequired => "mcp_tools_required",
            Self::PolicyUnavailable => "mcp_policy_unavailable",
        }
    }
}

fn document(base: &ConfigSnapshot) -> Result<&ConfigFile, EditError> {
    base.document
        .as_ref()
        .map_err(|_| EditError::InvalidConfiguration)
}

fn view(base: &ConfigSnapshot) -> Result<Snapshot, EditError> {
    let servers = document(base)?
        .mcp
        .servers
        .iter()
        .map(|(id, entry)| {
            let http_origin = match &entry.transport {
                McpTransport::StreamableHttp => Some(
                    Url::parse(&entry.url)
                        .map_err(|_| EditError::InvalidConfiguration)?
                        .origin()
                        .ascii_serialization(),
                ),
                McpTransport::Stdio(_) => None,
            };
            Ok(ServerSummary {
                id: id.clone(),
                transport: entry.transport.name(),
                enabled: entry.enabled,
                enabled_tools: entry.enabled_tools.clone(),
                http_origin,
            })
        })
        .collect::<Result<_, EditError>>()?;
    Ok(Snapshot {
        version: base.desktop_revision(),
        servers,
    })
}

pub(crate) fn read(store: &ConfigStore) -> Result<Snapshot, EditError> {
    view(&store.load_unobserved().map_err(|_| EditError::Unreadable)?)
}

fn load_expected(store: &ConfigStore, expected: &str) -> Result<ConfigSnapshot, EditError> {
    let base = store.load_unobserved().map_err(|_| EditError::Unreadable)?;
    if expected != base.desktop_revision() {
        return Err(EditError::VersionConflict);
    }
    Ok(base)
}

pub(crate) fn apply(
    store: &ConfigStore,
    expected_version: &str,
    edit: Edit,
) -> Result<Snapshot, EditError> {
    let base = load_expected(store, expected_version)?;
    let original = document(&base)?;
    let mut next = original.clone();
    let servers = &mut next.mcp.servers;
    match edit {
        Edit::Add { id, destination } => {
            if servers.contains_key(&id) {
                return Err(EditError::AlreadyExists);
            }
            let (transport, url) = destination.into_parts();
            servers.insert(
                id,
                McpServerConfig {
                    enabled: false,
                    transport,
                    url,
                    enabled_tools: Vec::new(),
                },
            );
        }
        Edit::Update {
            id,
            destination,
            enabled_tools,
        } => {
            let server = servers.get_mut(&id).ok_or(EditError::NotFound)?;
            if let Some(destination) = destination {
                let (transport, url) = destination.into_parts();
                if server.transport != transport || server.url != url {
                    server.transport = transport;
                    server.url = url;
                    server.enabled = false;
                    server.enabled_tools.clear();
                }
            }
            if let Some(enabled_tools) = enabled_tools {
                server.enabled_tools = enabled_tools;
            }
        }
        Edit::SetEnabled { id, enabled } => {
            let server = servers.get_mut(&id).ok_or(EditError::NotFound)?;
            if enabled && server.enabled_tools.is_empty() {
                return Err(EditError::ToolsRequired);
            }
            server.enabled = enabled;
        }
        Edit::Remove { id } => {
            servers.remove(&id).ok_or(EditError::NotFound)?;
        }
    }
    if next.mcp == original.mcp {
        return view(&base);
    }
    // ConfigStore validates the whole document, then locks and CAS-checks the
    // actual previous bytes; the opaque view token is not itself the lock.
    let saved = store.save(&base, &next).map_err(|error| match error.kind {
        ConfigStoreErrorKind::Unreadable => EditError::Unreadable,
        ConfigStoreErrorKind::InvalidConfiguration => EditError::InvalidEdit,
        ConfigStoreErrorKind::VersionConflict => EditError::VersionConflict,
        ConfigStoreErrorKind::Busy => EditError::Busy,
        ConfigStoreErrorKind::WriteProtected => EditError::ProtectedPath,
        _ => EditError::WriteFailed,
    })?;
    view(&saved)
}

/// Explicit user diagnostics for a saved definition, never for a draft. The
/// kernel owns bounded discovery and transport cleanup. No tool is invoked.
pub(crate) async fn check(
    store: &ConfigStore,
    expected_version: &str,
    id: &str,
    repository: &RepositoryBinding,
    data_root: Option<&LocalDataRoot>,
    cancellation: &TurnCancellation,
) -> Result<McpProbeReport, EditError> {
    let base = load_expected(store, expected_version)?;
    let document = document(&base)?;
    let saved = document.mcp.servers.get(id).ok_or(EditError::NotFound)?;
    if store.path().starts_with(repository.root()) || store.ensure_writable().is_err() {
        return Err(EditError::ProtectedPath);
    }
    let mut protected = store.command_protected_paths();
    protected.push(crate::siwc_management::accounts_root(store.path()));
    if let Some(root) = data_root {
        protected.push(root.path().to_path_buf());
    }
    let executable = std::env::current_exe().map_err(|_| EditError::PolicyUnavailable)?;
    protected.push(
        executable
            .parent()
            .ok_or(EditError::PolicyUnavailable)?
            .to_path_buf(),
    );
    let mut settings = document.permissions.clone();
    // Like SessionFactory::session_policy, use the restricted ceiling, not the
    // user's default interactive approval mode as a grant of unrestricted OS access.
    settings.mode = ApprovalMode::Ask;
    let permissions = settings
        .resolve(repository.root(), &protected)
        .map_err(|_| EditError::PolicyUnavailable)?;
    let report = McpSession::probe_saved(id, saved, &permissions, cancellation).await;
    // A check is not authoritative for a replacement config written meanwhile.
    load_expected(store, expected_version)?;
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        fs,
        path::PathBuf,
        sync::atomic::{AtomicU64, Ordering},
    };

    const SECRET_PATH: &str = "opaque-endpoint-segment";
    static NEXT: AtomicU64 = AtomicU64::new(0);

    struct Fixture(PathBuf);
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn test_store() -> (Fixture, ConfigStore) {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!(
            "cba-mcp-settings-{}-{stamp}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&root).unwrap();
        let fixture = Fixture(root);
        let store = ConfigStore::new(fixture.0.join("config.json"), None).unwrap();
        (fixture, store)
    }

    fn add(id: &str) -> Edit {
        Edit::Add {
            id: id.into(),
            destination: Destination::StreamableHttp {
                url: format!("https://example.test:8443/mcp/{SECRET_PATH}"),
            },
        }
    }

    #[test]
    fn missing_settings_inventory_never_creates_the_file_or_lock() {
        let (root, store) = test_store();
        let snapshot = read(&store).unwrap();
        assert_eq!(snapshot.version, "missing");
        assert!(snapshot.servers.is_empty());
        assert_eq!(fs::read_dir(&root.0).unwrap().count(), 0);
    }

    #[test]
    fn inventory_projects_only_configuration_and_update_can_keep_a_private_endpoint() {
        let (_root, store) = test_store();
        let initial = apply(&store, "missing", add("sample")).unwrap();
        let json = serde_json::to_value(&initial).unwrap();
        assert_eq!(
            json["servers"],
            serde_json::json!([{
                "id": "sample", "enabled": false, "transport": "streamable_http",
                "enabledTools": [], "httpOrigin": "https://example.test:8443"
            }]),
        );
        assert!(!json.to_string().contains(SECRET_PATH));
        let updated = apply(
            &store,
            &initial.version,
            Edit::Update {
                id: "sample".into(),
                destination: None,
                enabled_tools: Some(vec!["read-summary".into()]),
            },
        )
        .unwrap();
        assert_eq!(updated.servers[0].enabled_tools, ["read-summary"]);
        let actual = store.load_unobserved().unwrap().document.unwrap();
        assert!(actual.mcp.servers["sample"].url.ends_with(SECRET_PATH));
    }

    #[test]
    fn mutations_are_exact_and_invalid_edits_do_not_replace_the_original() {
        let (_root, store) = test_store();
        let first = apply(&store, "missing", add("sample")).unwrap();
        let original = fs::read(store.path()).unwrap();
        assert_eq!(
            apply(&store, &first.version, add("sample")),
            Err(EditError::AlreadyExists)
        );
        assert_eq!(
            apply(
                &store,
                &first.version,
                Edit::Update {
                    id: "sample".into(),
                    destination: Some(Destination::StreamableHttp {
                        url: "https://example.test/mcp?unsafe=secret".into(),
                    }),
                    enabled_tools: None,
                },
            ),
            Err(EditError::InvalidEdit),
        );
        assert_eq!(fs::read(store.path()).unwrap(), original);
        let selected = apply(
            &store,
            &first.version,
            Edit::Update {
                id: "sample".into(),
                destination: None,
                enabled_tools: Some(vec!["read-report".into()]),
            },
        )
        .unwrap();
        let ready = apply(
            &store,
            &selected.version,
            Edit::SetEnabled {
                id: "sample".into(),
                enabled: true,
            },
        )
        .unwrap();
        assert!(ready.servers[0].enabled);
        let removed = apply(
            &store,
            &ready.version,
            Edit::Remove {
                id: "sample".into(),
            },
        )
        .unwrap();
        assert_eq!(
            apply(
                &store,
                &removed.version,
                Edit::Remove {
                    id: "sample".into()
                }
            ),
            Err(EditError::NotFound),
        );
        assert!(read(&store).unwrap().servers.is_empty());
    }

    #[test]
    fn register_disabled_with_no_tools_and_require_explicit_opt_in_after_selection() {
        let (_root, store) = test_store();
        let initial = apply(&store, "missing", add("sample")).unwrap();
        assert!(!initial.servers[0].enabled);
        assert!(initial.servers[0].enabled_tools.is_empty());
        assert_eq!(
            apply(
                &store,
                &initial.version,
                Edit::SetEnabled {
                    id: "sample".into(),
                    enabled: true
                }
            )
            .unwrap_err()
            .code(),
            "mcp_tools_required",
        );
        assert_eq!(read(&store).unwrap(), initial);
    }

    #[test]
    fn replacing_destination_clears_old_selection_and_disables_the_entry() {
        let (_root, store) = test_store();
        let first = apply(&store, "missing", add("sample")).unwrap();
        let selected = apply(
            &store,
            &first.version,
            Edit::Update {
                id: "sample".into(),
                destination: None,
                enabled_tools: Some(vec!["read-report".into()]),
            },
        )
        .unwrap();
        let enabled = apply(
            &store,
            &selected.version,
            Edit::SetEnabled {
                id: "sample".into(),
                enabled: true,
            },
        )
        .unwrap();
        let replaced = apply(
            &store,
            &enabled.version,
            Edit::Update {
                id: "sample".into(),
                destination: Some(Destination::StreamableHttp {
                    url: "https://other.example.test/secret-path".into(),
                }),
                enabled_tools: None,
            },
        )
        .unwrap();
        assert!(!replaced.servers[0].enabled);
        assert!(replaced.servers[0].enabled_tools.is_empty());
        assert_eq!(
            replaced.servers[0].http_origin.as_deref(),
            Some("https://other.example.test")
        );
    }

    #[test]
    fn stdio_inventory_does_not_project_launch_or_environment_fields() {
        let (_root, store) = test_store();
        let launch = if cfg!(windows) {
            r"C:\cba-fixture\private-program.exe"
        } else {
            "/cba-fixture/private-program"
        };
        let added = apply(
            &store,
            "missing",
            Edit::Add {
                id: "native".into(),
                destination: Destination::Stdio {
                    command: launch.into(),
                    args: vec!["private-fixture-arg".into()],
                    cwd: Some("private-fixture-dir".into()),
                    env_vars: vec!["PRIVATE_FIXTURE_ENV".into()],
                },
            },
        )
        .unwrap();
        assert_eq!(
            serde_json::to_value(&added).unwrap()["servers"],
            serde_json::json!([{
                "id": "native", "transport": "stdio", "enabled": false, "enabledTools": []
            }])
        );
        let doc = store.load_unobserved().unwrap().document.unwrap();
        let McpTransport::Stdio(launch_spec) = &doc.mcp.servers["native"].transport else {
            panic!("expected stored stdio spec");
        };
        assert_eq!(launch_spec.command, launch);
        assert_eq!(launch_spec.args, ["private-fixture-arg"]);
        assert_eq!(launch_spec.env_vars, ["PRIVATE_FIXTURE_ENV"]);
    }

    #[tokio::test]
    async fn diagnostic_requires_a_saved_definition_at_the_expected_revision() {
        let (root, store) = test_store();
        let workspace = root.0.join("workspace");
        fs::create_dir(&workspace).unwrap();
        let repository = RepositoryBinding::new(workspace).unwrap();
        let cancel = TurnCancellation::new();
        assert!(matches!(
            check(&store, "old-version", "missing", &repository, None, &cancel).await,
            Err(EditError::VersionConflict)
        ));
        assert!(matches!(
            check(&store, "missing", "missing", &repository, None, &cancel).await,
            Err(EditError::NotFound)
        ));
        assert!(!store.path().exists());
    }

    #[test]
    fn stale_revision_cannot_clobber_a_separate_settings_writer() {
        let (_root, store) = test_store();
        let first = apply(&store, "missing", add("sample")).unwrap();
        let other_client = ConfigStore::new(store.path(), None).unwrap();
        let base = other_client.load_unobserved().unwrap();
        let mut changed = document(&base).unwrap().clone();
        changed.permissions.mode = ApprovalMode::Auto;
        let newest = other_client.save(&base, &changed).unwrap();
        assert_eq!(
            apply(&store, &first.version, add("second")),
            Err(EditError::VersionConflict),
        );
        let saved = apply(&store, &newest.desktop_revision(), add("second")).unwrap();
        assert_eq!(saved.servers.len(), 2);
        let actual = store.load_unobserved().unwrap().document.unwrap();
        assert_eq!(actual.permissions.mode, ApprovalMode::Auto);
    }
}
