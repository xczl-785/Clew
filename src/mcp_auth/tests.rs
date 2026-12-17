use super::*;
use crate::config_store::ConfigStoreErrorKind;
use crate::mcp_management::{self, Destination, Edit, OAuthDestination};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs,
    sync::{
        Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
};

#[derive(Default)]
struct Memory {
    records: Mutex<BTreeMap<String, Vec<u8>>>,
    reads: AtomicUsize,
    clears: AtomicUsize,
    clear_fails: AtomicBool,
}
impl ProtectedRecords for Memory {
    fn get(&self, name: &str) -> Result<Option<Vec<u8>>, OAuthError> {
        self.reads.fetch_add(1, Ordering::Relaxed);
        Ok(self.records.lock().unwrap().get(name).cloned())
    }
    fn put(&self, name: &str, value: &[u8]) -> Result<(), OAuthError> {
        self.records
            .lock()
            .unwrap()
            .insert(name.into(), value.into());
        Ok(())
    }
    fn clear(&self, name: &str) -> Result<(), OAuthError> {
        self.clears.fetch_add(1, Ordering::Relaxed);
        if self.clear_fails.load(Ordering::Relaxed) {
            return Err(OAuthError::Storage);
        }
        self.records.lock().unwrap().remove(name);
        Ok(())
    }
}

#[cfg(any(target_os = "macos", windows))]
struct Fixture {
    _temp: tempfile::TempDir,
    store: ConfigStore,
    vault: McpAuthVault,
    memory: Arc<Memory>,
    binding: OAuthBinding,
    version: String,
}
#[cfg(any(target_os = "macos", windows))]
impl Fixture {
    fn new() -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap().join("data");
        fs::create_dir(&root).unwrap();
        let path = root.join("config.json");
        fs::write(&path, json!({"mcp":{"servers":{
            "fixture":{"enabled":true,"transport":"streamable_http","url":"https://resource.example.test/mcp","enabled_tools":["lookup"],
                "oauth":{"issuer":"https://issuer.example.test/tenant","client_id":"fixture-public"}},
            "other":{"enabled":false,"transport":"streamable_http","url":"https://other.example.test/mcp","oauth":{}}
        }}}).to_string()).unwrap();
        let store = ConfigStore::new(&path, None).unwrap();
        let snapshot = store.load_unobserved().unwrap();
        let binding = OAuthBinding::for_server(
            "fixture",
            &snapshot.document.as_ref().unwrap().mcp.servers["fixture"],
        )
        .unwrap()
        .unwrap();
        let version = snapshot.desktop_revision();
        let memory = Arc::new(Memory::default());
        let vault = McpAuthVault {
            #[cfg(windows)]
            root_identity: windows_native::root_identity(&root),
            root,
            config: store.path().into(),
            storage: memory.clone(),
        };
        Self {
            _temp: tmp,
            store,
            vault,
            memory,
            binding,
            version,
        }
    }

    fn grant(&self, expires_at: Option<u64>, access: &str) -> OAuthGrant {
        self.grant_with_refresh(expires_at, access, "SYNTHETIC_ROTATION_SECRET")
    }
    fn grant_with_refresh(
        &self,
        expires_at: Option<u64>,
        access: &str,
        refresh: &str,
    ) -> OAuthGrant {
        serde_json::from_value(json!({
            "binding": self.binding, "issuer":"https://issuer.example.test/tenant",
            "client_id":"fixture-public", "token_endpoint":"https://issuer.example.test/token",
            "access":access, "refresh":refresh, "expires_at":expires_at,
            "scopes":["tools:read"]
        }))
        .unwrap()
    }
    fn install(&self, expires_at: Option<u64>) {
        let ticket = self
            .vault
            .reserve(self.binding.clone(), &self.version)
            .ok()
            .unwrap();
        self.vault
            .install(
                &ticket,
                self.grant(expires_at, "SYNTHETIC_FIRST_ACCESS"),
                &TurnCancellation::new(),
            )
            .unwrap();
    }
    fn assert_no_private_projection(&self) {
        let snapshot = mcp_management::read_with_auth(&self.store, Some(&self.vault)).unwrap();
        let visible = serde_json::to_string(&snapshot).unwrap();
        for forbidden in [
            "SYNTHETIC_",
            "issuer.example.test",
            "fixture-public",
            "/token",
            "/mcp",
        ] {
            assert!(
                !visible.contains(forbidden),
                "private auth text escaped projection"
            );
        }
        let data_dir = self.vault.root.join("mcp-oauth-locks");
        for file in fs::read_dir(data_dir).unwrap() {
            let file = file.unwrap().path();
            let text = fs::read_to_string(file).unwrap();
            assert!(text.is_empty() || serde_json::from_str::<Value>(&text).is_ok());
            assert!(
                !text.contains("SYNTHETIC_")
                    && !text.contains("issuer")
                    && !text.contains("access")
                    && !text.contains("refresh")
            );
        }
    }
}

#[cfg(any(target_os = "macos", windows))]
#[tokio::test]
async fn mcp_oauth_lazy_status_superseeds_stale_ticket_and_never_exposes_secret() {
    let f = Fixture::new();
    assert_eq!(f.vault.status(&f.binding), AuthorizationStatus::SignedOut);
    assert_eq!(
        f.memory.reads.load(Ordering::Relaxed),
        0,
        "no authorization index must not open a vault"
    );
    let a = f.vault.reserve(f.binding.clone(), &f.version).ok().unwrap();
    let b = f.vault.reserve(f.binding.clone(), &f.version).ok().unwrap();
    let cancel = TurnCancellation::new();
    assert_eq!(
        f.vault
            .install(&a, f.grant(None, "SYNTHETIC_STALE"), &cancel),
        Err(OAuthError::BindingChanged)
    );
    f.vault.abandon(&a).unwrap();
    f.vault
        .install(&b, f.grant(None, "SYNTHETIC_GOOD"), &cancel)
        .unwrap();
    let before = f
        .vault
        .access(&f.binding, &cancel)
        .await
        .unwrap()
        .unwrap()
        .grant_epoch();
    assert!(matches!(
        f.vault.reserve(f.binding.clone(), &f.version),
        Err(ReserveError::AlreadyAuthorized)
    ));
    assert!(f.vault.current(&f.binding, before).await.unwrap());
    f.assert_no_private_projection();
    f.vault.logout(&f.binding, &f.version).unwrap();
    assert!(!f.vault.current(&f.binding, before).await.unwrap());
    assert_eq!(f.vault.status(&f.binding), AuthorizationStatus::SignedOut);
    assert_eq!(
        f.vault
            .install(&b, f.grant(None, "SYNTHETIC_OLD_CALLBACK"), &cancel),
        Err(OAuthError::BindingChanged)
    );
    assert!(
        f.memory
            .records
            .lock()
            .unwrap()
            .values()
            .all(|v| !String::from_utf8_lossy(v).contains("SYNTHETIC_"))
    );
}

#[cfg(any(target_os = "macos", windows))]
#[tokio::test]
async fn mcp_oauth_refresh_rotates_same_epoch_and_abandoned_rotation_is_not_retried() {
    let f = Fixture::new();
    f.install(Some(time_now().saturating_sub(1)));
    let cancel = TurnCancellation::new();
    let pinned = f.vault.read("fixture").unwrap().epoch;
    let Access::Refresh {
        old,
        epoch,
        _flight: guard,
    } = f.vault.access_step(&f.binding).unwrap()
    else {
        panic!("must hold real refresh file lock");
    };
    assert_eq!(old.refresh_token(), Some("SYNTHETIC_ROTATION_SECRET"));
    assert_eq!(epoch, pinned);
    assert!(f.vault.current(&f.binding, pinned).await.unwrap());
    assert_eq!(f.vault.status(&f.binding), AuthorizationStatus::Authorized);
    assert!(matches!(
        f.vault.clone().reserve(f.binding.clone(), &f.version),
        Err(ReserveError::AlreadyAuthorized)
    ));
    assert!(matches!(
        f.vault.clone().access_step(&f.binding),
        Ok(Access::Wait)
    ));
    assert!(
        f.memory
            .records
            .lock()
            .unwrap()
            .values()
            .all(|v| !String::from_utf8_lossy(v).contains("SYNTHETIC_"))
    );
    let refreshed = f
        .vault
        .settle_refresh(
            &f.binding,
            epoch,
            Ok(f.grant(None, "SYNTHETIC_ROTATED")),
            &cancel,
        )
        .unwrap()
        .unwrap();
    drop(guard);
    assert_eq!(refreshed.grant_epoch(), pinned);
    assert!(f.vault.current(&f.binding, pinned).await.unwrap());

    f.vault.logout(&f.binding, &f.version).unwrap();
    f.install(Some(time_now().saturating_sub(1)));
    let Access::Refresh {
        epoch,
        _flight: guard,
        ..
    } = f.vault.access_step(&f.binding).unwrap()
    else {
        panic!("must enter in-flight refresh");
    };
    drop(guard); // simulated disappearance; persistent record retains uncertainty.
    assert!(matches!(
        f.vault.access_step(&f.binding),
        Err(OAuthError::RefreshUnconfirmed)
    ));
    assert!(matches!(
        f.vault.access_step(&f.binding),
        Ok(Access::Missing)
    ));
    assert_eq!(
        f.vault.status(&f.binding),
        AuthorizationStatus::ReauthorizationRequired
    );
    assert!(!f.vault.current(&f.binding, epoch).await.unwrap());
}

#[cfg(any(target_os = "macos", windows))]
#[tokio::test]
async fn mcp_oauth_abandoned_refresh_can_explicitly_reauthorize_without_replaying() {
    let f = Fixture::new();
    f.install(Some(time_now().saturating_sub(1)));
    let Access::Refresh { epoch, _flight, .. } = f.vault.access_step(&f.binding).unwrap() else {
        panic!("must start refresh");
    };
    let other = f.vault.clone();
    drop(_flight); // Persistent state was saved, but no worker remains.
    let lock_path = f
        .vault
        .root
        .join("mcp-oauth-locks")
        .join(f.vault.label("refresh-lock-v1", "fixture"));
    let bytes = f
        .memory
        .get(&f.vault.record_name("fixture"))
        .unwrap()
        .unwrap();
    assert_eq!(
        other.status(&f.binding),
        AuthorizationStatus::ReauthorizationRequired
    );
    assert_eq!(
        f.memory
            .get(&f.vault.record_name("fixture"))
            .unwrap()
            .unwrap(),
        bytes,
        "status does not rewrite protected records"
    );
    assert!(!String::from_utf8_lossy(&bytes).contains("SYNTHETIC_ROTATION_SECRET"));
    // A missing flight file also indicates no owner. Reading status must not
    // create one, and direct reauthorization must still work.
    fs::remove_file(&lock_path).unwrap();
    assert_eq!(
        other.status(&f.binding),
        AuthorizationStatus::ReauthorizationRequired
    );
    assert!(!lock_path.exists());
    let ticket = other.reserve(f.binding.clone(), &f.version).ok().unwrap();
    assert!(ticket.epoch > epoch);
    assert!(!lock_path.exists());
    assert!(matches!(other.access_step(&f.binding), Ok(Access::Missing)));
    let cancel = TurnCancellation::new();
    assert!(matches!(
        f.vault
            .settle_refresh(&f.binding, epoch, Ok(f.grant(None, "OLD_FLIGHT")), &cancel),
        Err(OAuthError::BindingChanged)
    ));
    other
        .install(&ticket, f.grant(None, "NEW_TICKET"), &cancel)
        .unwrap();
    assert_eq!(other.status(&f.binding), AuthorizationStatus::Authorized);
}

#[cfg(any(target_os = "macos", windows))]
#[tokio::test]
async fn mcp_oauth_confirmed_rotation_is_persisted_even_when_caller_cancels() {
    let f = Fixture::new();
    f.install(Some(time_now().saturating_sub(1)));
    let Access::Refresh {
        old,
        epoch,
        _flight: guard,
    } = f.vault.access_step(&f.binding).unwrap()
    else {
        panic!("must enter refresh");
    };
    assert_eq!(old.refresh_token(), Some("SYNTHETIC_ROTATION_SECRET"));

    let cancel = TurnCancellation::new();
    cancel.cancel();
    assert!(matches!(
        f.vault.settle_refresh(
            &f.binding,
            epoch,
            Ok(f.grant_with_refresh(
                Some(time_now().saturating_sub(1)),
                "SYNTHETIC_NEW_ACCESS",
                "SYNTHETIC_NEW_REFRESH",
            )),
            &cancel
        ),
        Err(OAuthError::Cancelled)
    ));
    drop(guard);
    // A subsequent refresh reads back its input through the protected store,
    // rather than reusing the request-local candidate or the consumed secret.
    let Access::Refresh {
        old,
        epoch: next_epoch,
        ..
    } = f.vault.clone().access_step(&f.binding).unwrap()
    else {
        panic!("confirmed rotation must survive cancellation");
    };
    assert_eq!(old.access_token(), "SYNTHETIC_NEW_ACCESS");
    assert_eq!(old.refresh_token(), Some("SYNTHETIC_NEW_REFRESH"));
    assert_eq!(next_epoch, epoch);
    f.assert_no_private_projection();
}

#[cfg(any(target_os = "macos", windows))]
#[tokio::test]
async fn retired_plugin_oauth_purge_refuses_live_id_and_retries_only_exact_record() {
    use clew::mcp::oauth::OAuthConfig;
    let f = Fixture::new();
    let id = "clew_notion";
    let (row, revision) =
        managed_fixture_server(&f, id, McpTransport::OAuthHttp(OAuthConfig::default()));
    let binding = OAuthBinding::for_server(id, &row).unwrap().unwrap();
    // Reserve a protected record; purge is exact even before a grant arrives.
    f.vault.reserve(binding, &revision).ok().unwrap();
    let original_fence = f.vault.fence(id).unwrap();
    let exact = f.vault.record_name(id);
    let other = f.vault.record_name("other");
    f.memory.put(&other, b"fixture-unrelated").unwrap();

    assert_eq!(
        f.vault.purge_retired_plugin_oauth("fixture"),
        Err(OAuthError::InvalidConfiguration)
    );
    assert_eq!(
        f.vault.purge_retired_plugin_oauth(id),
        Err(OAuthError::BindingChanged)
    );
    let base = f.store.load_unobserved().unwrap();
    let mut document = base.document.as_ref().unwrap().clone();
    document.mcp.servers.get_mut(id).unwrap().owner = McpOwner::Manual;
    let manual = f.store.save(&base, &document).unwrap();
    assert_eq!(
        f.vault.purge_retired_plugin_oauth(id),
        Err(OAuthError::BindingChanged)
    );
    assert_eq!(f.memory.clears.load(Ordering::Relaxed), 0);

    document.mcp.servers.remove(id).unwrap();
    f.store.save(&manual, &document).unwrap();

    f.memory.clear_fails.store(true, Ordering::Relaxed);
    assert_eq!(
        f.vault.purge_retired_plugin_oauth(id),
        Err(OAuthError::Storage)
    );
    assert!(f.memory.get(&exact).unwrap().is_some());
    let retired = f.vault.fence(id).unwrap();
    assert_eq!(retired.registration, original_fence.registration + 1);
    assert!(!retired.protected_present);

    f.memory.clear_fails.store(false, Ordering::Relaxed);
    f.vault.purge_retired_plugin_oauth(id).unwrap();
    assert!(f.memory.get(&exact).unwrap().is_none());
    assert_eq!(
        f.memory.get(&other).unwrap().as_deref(),
        Some(b"fixture-unrelated".as_slice())
    );
    assert_eq!(
        f.vault.fence(id).unwrap().registration,
        retired.registration,
        "retry must not advance the fence again"
    );
}

#[cfg(any(target_os = "macos", windows))]
fn managed_fixture_server(
    f: &Fixture,
    id: &str,
    transport: McpTransport,
) -> (McpServerConfig, String) {
    let plugin = plugins::by_server(id).unwrap();
    let installed = plugins::PluginInstall {
        enabled: true,
        ..Default::default()
    };
    let row = McpServerConfig {
        owner: McpOwner::Plugin(plugin.id.into()),
        enabled: true,
        transport,
        url: plugin.endpoint.into(),
        enabled_tools: plugin.tools(&installed.options),
        allow_resources: false,
        plugin_headers: plugin.headers(&installed.options),
    };
    let base = f.store.load_unobserved().unwrap();
    let mut doc = base.document.as_ref().unwrap().clone();
    doc.plugins.installed.insert(plugin.id.into(), installed);
    doc.mcp.servers.insert(id.into(), row.clone());
    let accepted = f.store.save(&base, &doc).unwrap();
    (row, accepted.desktop_revision())
}

#[cfg(any(target_os = "macos", windows))]
#[test]
fn managed_oauth_late_401_never_expires_same_epoch_rotated_access() {
    use clew::mcp::oauth::OAuthConfig;
    let f = Fixture::new();
    let id = "clew_notion";
    let (row, revision) =
        managed_fixture_server(&f, id, McpTransport::OAuthHttp(OAuthConfig::default()));
    let binding = OAuthBinding::for_server(id, &row).unwrap().unwrap();
    let ticket = f.vault.reserve(binding.clone(), &revision).ok().unwrap();
    let make_grant = |access: &str, refresh: &str, expires_at| {
        serde_json::from_value(json!({
            "binding": binding, "issuer": "https://mcp.notion.com",
            "client_id": "fixture-client", "token_endpoint": "https://mcp.notion.com/token",
            "access": access, "refresh": refresh, "expires_at": expires_at,
            "scopes": ["default"]
        }))
        .unwrap()
    };
    let cancel = TurnCancellation::new();
    f.vault
        .install(
            &ticket,
            make_grant(
                "fixture-old",
                "fixture-old-refresh",
                time_now().saturating_sub(1),
            ),
            &cancel,
        )
        .unwrap();
    let Access::Refresh { epoch, _flight, .. } = f.vault.access_step(&binding).unwrap() else {
        panic!("must enter refresh");
    };
    let old = OAuthAccess::new("fixture-old", epoch).unwrap();
    let new = f
        .vault
        .settle_refresh(
            &binding,
            epoch,
            Ok(make_grant(
                "fixture-new",
                "fixture-new-refresh",
                time_now() + 120,
            )),
            &cancel,
        )
        .unwrap()
        .unwrap();
    drop(_flight);

    f.vault.mark_grant_rejected(&binding, &old).unwrap();
    assert_eq!(f.vault.status(&binding), AuthorizationStatus::Authorized);
    f.vault.mark_grant_rejected(&binding, &new).unwrap();
    assert_eq!(
        f.vault.status(&binding),
        AuthorizationStatus::ReauthorizationRequired
    );
    assert!(matches!(f.vault.access_step(&binding), Ok(Access::Missing)));
}

#[cfg(any(target_os = "macos", windows))]
#[test]
fn managed_bearer_401_marks_only_exact_reference_without_reading_native_secret() {
    for id in ["clew_github", "clew_context7"] {
        let f = Fixture::new();
        let old = "mcp-bearer-old-fixture";
        let new = "mcp-bearer-new-fixture";
        let (row, _) = managed_fixture_server(&f, id, McpTransport::BearerHttp(old.into()));
        let url = url::Url::parse(&row.url).unwrap();
        f.vault.mark_bearer_rejected(id, &url, old).unwrap();
        assert!(f.vault.bearer_rejected(id, &row.url, old));
        assert!(!f.vault.bearer_rejected(id, &row.url, new));
        assert!(
            !f.vault
                .bearer_rejected(id, "https://other.example.test/mcp/", old)
        );
        assert!(matches!(
            f.vault.resolve_bearer(id, &url, old),
            Err(OAuthError::Required)
        ));

        managed_fixture_server(&f, id, McpTransport::BearerHttp(new.into()));
        assert_eq!(
            f.vault.mark_bearer_rejected(id, &url, old),
            Err(OAuthError::BindingChanged)
        );
        assert!(!f.vault.bearer_rejected(id, &row.url, new));
        assert_eq!(f.memory.reads.load(Ordering::Relaxed), 0);

        let marker = fs::read_to_string(f.vault.fence_path(id)).unwrap();
        assert!(!marker.contains(old) && !marker.contains(&row.url));
    }
}

#[cfg(any(target_os = "macos", windows))]
#[tokio::test]
async fn mcp_oauth_failed_config_cas_keeps_old_grant_but_confirmed_binding_aba_cannot_revive() {
    let f = Fixture::new();
    f.install(None);
    let cancel = TurnCancellation::new();
    let before = f
        .vault
        .access(&f.binding, &cancel)
        .await
        .unwrap()
        .unwrap()
        .grant_epoch();
    let original = f.store.load_unobserved().unwrap();
    let mut alternative = original.document.as_ref().unwrap().clone();
    let mut competing = alternative.clone();
    competing.permissions.mode = clew::approvals::ApprovalMode::Auto;
    alternative.mcp.servers.get_mut("fixture").unwrap().url = "https://new.example.test/mcp".into();

    let pending = f.vault.prepare_destination("fixture", &f.version).unwrap();
    let winning = f.store.save(&original, &competing).unwrap();
    let conflict = f.store.save(&original, &alternative).err().unwrap();
    assert_eq!(conflict.kind, ConfigStoreErrorKind::VersionConflict);
    pending.finish(false).unwrap();
    assert!(f.vault.current(&f.binding, before).await.unwrap());
    assert_eq!(f.memory.clears.load(Ordering::Relaxed), 0);

    let changed = mcp_management::apply_with_auth(
        &f.store,
        &winning.desktop_revision(),
        Edit::Update {
            id: "fixture".into(),
            destination: Some(Destination::StreamableHttp {
                url: "https://new.example.test/mcp".into(),
                oauth: Some(OAuthDestination {
                    issuer: Some("https://issuer.example.test/tenant".into()),
                    client_id: Some("fixture-public".into()),
                }),
            }),
            enabled_tools: None,
            allow_resources: None,
        },
        Some(&f.vault),
    )
    .unwrap();
    assert!(
        changed
            .servers
            .iter()
            .any(|s| s.id == "fixture" && s.authorization == Some(AuthorizationStatus::SignedOut))
    );
    assert_eq!(f.memory.clears.load(Ordering::Relaxed), 1);
    let current = f.store.load_unobserved().unwrap();
    // Even restoring exactly the old destination/ordinary bytes does not revive its grant.
    f.store
        .save(&current, original.document.as_ref().unwrap())
        .unwrap();
    assert!(!f.vault.current(&f.binding, before).await.unwrap());
    assert_eq!(f.vault.status(&f.binding), AuthorizationStatus::SignedOut);
}

#[test]
fn mcp_oauth_browser_input_is_https_and_cannot_carry_a_local_or_credential_url() {
    assert!(checked_browser_url("https://auth.example.test/authorize?state=synthetic").is_ok());
    for rejected in [
        "http://auth.example.test/authorize?state=synthetic",
        "https://127.0.0.1/authorize?state=synthetic",
        "https://host.local/authorize?state=synthetic",
        "https://user:synthetic@auth.example.test/authorize?state=synthetic",
        "https://auth.example.test/authorize?state=synthetic#secret",
        "https://auth.example.test/authorize",
        "javascript:synthetic",
    ] {
        assert_eq!(checked_browser_url(rejected), Err(OAuthError::PolicyDenied));
    }
}

#[cfg(any(target_os = "macos", windows))]
#[tokio::test]
async fn mcp_resource_grant_edit_keeps_existing_oauth_binding_and_epoch() {
    let f = Fixture::new();
    let cancel = TurnCancellation::new();
    f.install(None);
    let epoch = f
        .vault
        .access(&f.binding, &cancel)
        .await
        .unwrap()
        .unwrap()
        .grant_epoch();
    let edit = |allow| Edit::Update {
        id: "fixture".into(),
        destination: None,
        enabled_tools: None,
        allow_resources: Some(allow),
    };
    let on =
        mcp_management::apply_with_auth(&f.store, &f.version, edit(true), Some(&f.vault)).unwrap();
    let row = on.servers.iter().find(|row| row.id == "fixture").unwrap();
    assert!(row.allow_resources && row.enabled);
    assert_eq!(row.authorization, Some(AuthorizationStatus::Authorized));
    assert!(f.vault.current(&f.binding, epoch).await.unwrap());
    let off = mcp_management::apply_with_auth(&f.store, &on.version, edit(false), Some(&f.vault))
        .unwrap();
    let row = off.servers.iter().find(|row| row.id == "fixture").unwrap();
    assert!(!row.allow_resources && row.enabled);
    assert!(f.vault.current(&f.binding, epoch).await.unwrap());
    assert_eq!(f.memory.clears.load(Ordering::Relaxed), 0);
}

#[cfg(windows)]
#[tokio::test]
async fn windows_native_vault_uses_dpapi_for_atomic_large_grant_and_exact_logout() {
    let f = Fixture::new();
    // Feed the normal (non-verbatim) form, as LocalDataRoot::resolve does.
    let root = LocalDataRoot::new(dunce::simplified(&f.vault.root));
    let vault = McpAuthVault::system(&root, &f.store);
    assert!(McpAuthVault::supported());
    assert_eq!(vault.status(&f.binding), AuthorizationStatus::SignedOut);
    assert!(!root.path().join("mcp-oauth-locks").exists());
    assert!(!root.path().join("mcp-oauth-records").exists());

    let cancel = TurnCancellation::new();
    let access = "WIN_DPAPI_OLD_MARKER".repeat(300);
    let refresh = "WIN_DPAPI_OLD_REFRESH".repeat(300);
    let ticket = vault.reserve(f.binding.clone(), &f.version).ok().unwrap();
    vault
        .install(
            &ticket,
            f.grant_with_refresh(Some(time_now().saturating_sub(1)), &access, &refresh),
            &cancel,
        )
        .unwrap();
    let name = vault.record_name("fixture");
    let record = root
        .path()
        .join("mcp-oauth-records")
        .join(format!("{name}.dpapi"));
    let ciphertext = fs::read(&record).unwrap();
    assert!(ciphertext.len() > 2_560);
    assert!(!String::from_utf8_lossy(&ciphertext).contains("WIN_DPAPI_OLD"));
    assert!(!String::from_utf8_lossy(&fs::read(f.store.path()).unwrap()).contains("WIN_DPAPI_OLD"));

    // New process-style view recovers the same scoped DPAPI record. Rotation
    // persists a checked new pair even if the caller cancels after confirmation.
    let alias = LocalDataRoot::new(fs::canonicalize(root.path()).unwrap());
    let reopened = McpAuthVault::system(&alias, &f.store);
    assert_eq!(reopened.record_name("fixture"), name);
    let Access::Refresh {
        old,
        epoch,
        _flight,
    } = reopened.access_step(&f.binding).unwrap()
    else {
        panic!("DPAPI record could not be reopened for rotation");
    };
    assert_eq!(old.refresh_token(), Some(refresh.as_str()));
    assert_eq!(vault.status(&f.binding), AuthorizationStatus::Authorized);
    assert!(matches!(
        vault.reserve(f.binding.clone(), &f.version),
        Err(ReserveError::AlreadyAuthorized)
    ));
    assert!(!String::from_utf8_lossy(&fs::read(&record).unwrap()).contains("WIN_DPAPI_OLD"));

    let new = "WIN_DPAPI_NEW_ACCESS".repeat(300);
    let new_refresh = "WIN_DPAPI_NEW_REFRESH".repeat(300);
    cancel.cancel();
    assert!(matches!(
        reopened.settle_refresh(
            &f.binding,
            epoch,
            Ok(f.grant_with_refresh(None, &new, &new_refresh)),
            &cancel
        ),
        Err(OAuthError::Cancelled)
    ));
    drop(_flight);
    let fresh = McpAuthVault::system(&root, &f.store);
    let Phase::Ready { grant } = fresh.read("fixture").unwrap().phase else {
        panic!("rotated grant did not persist");
    };
    assert_eq!(grant.refresh_token(), Some(new_refresh.as_str()));
    assert_eq!(grant.access_token(), new);
    assert_ne!(fs::read(&record).unwrap(), ciphertext);

    let other = vault.record_name("other");
    fresh
        .storage
        .put(&other, b"other synthetic record")
        .unwrap();
    // A renamed/copied ciphertext must not decode under a second ID, even
    // when the same Windows account owns both records.
    let reject = vault.record_name("not_fixture");
    let reject_path = record.with_file_name(format!("{reject}.dpapi"));
    fs::copy(&record, &reject_path).unwrap();
    assert!(matches!(
        fresh.storage.get(&reject),
        Err(OAuthError::Storage)
    ));
    fresh.storage.clear(&reject).unwrap();

    let alternate = LocalDataRoot::new(root.path().join("other-root"));
    let alternate = McpAuthVault::system(&alternate, &f.store);
    alternate
        .storage
        .put(&alternate.record_name("fixture"), b"alternate root")
        .unwrap();
    let alternate_name = alternate.record_name("fixture");
    let alternate_record = alternate
        .root
        .join("mcp-oauth-records")
        .join(format!("{alternate_name}.dpapi"));
    fs::copy(&record, &alternate_record).unwrap();
    assert!(matches!(
        alternate.storage.get(&alternate_name),
        Err(OAuthError::Storage)
    ));

    let stage = record.with_extension("stage");
    fs::copy(&record, &stage).unwrap();
    fresh.logout(&f.binding, &f.version).unwrap();
    assert_eq!(fresh.status(&f.binding), AuthorizationStatus::SignedOut);
    assert!(!record.exists() && !stage.exists());
    assert_eq!(
        fresh.storage.get(&other).unwrap().as_deref(),
        Some(b"other synthetic record".as_slice())
    );
    assert!(alternate_record.exists());
}

#[cfg(windows)]
#[test]
fn windows_native_vault_refuses_hard_link_at_owned_filename() {
    let f = Fixture::new();
    let root = LocalDataRoot::new(dunce::simplified(&f.vault.root));
    let vault = McpAuthVault::system(&root, &f.store);
    let first = vault.record_name("fixture");
    let other = vault.record_name("other");
    vault.storage.put(&first, b"synthetic payload").unwrap();
    let dir = root.path().join("mcp-oauth-records");
    let file = dir.join(format!("{first}.dpapi"));
    let alias = dir.join(format!("{other}.dpapi"));
    fs::hard_link(&file, &alias).unwrap();
    let original = fs::read(&file).unwrap();
    assert!(matches!(
        vault.storage.get(&first),
        Err(OAuthError::Storage)
    ));
    assert_eq!(
        vault.storage.put(&other, b"replacement"),
        Err(OAuthError::Storage)
    );
    assert_eq!(vault.storage.clear(&other), Err(OAuthError::Storage));
    assert_eq!(fs::read(&file).unwrap(), original);
    assert_eq!(fs::read(&alias).unwrap(), original);
}

#[cfg(windows)]
#[test]
#[ignore = "requires Windows symlink privilege/Developer Mode"]
fn windows_native_vault_refuses_redirected_directories_and_files() {
    use std::os::windows::fs::{symlink_dir, symlink_file};
    let f = Fixture::new();
    let external = tempfile::tempdir().unwrap();
    let root = LocalDataRoot::new(dunce::simplified(&f.vault.root));
    let vault = McpAuthVault::system(&root, &f.store);
    let id = vault.record_name("fixture");

    // Neither a redirected logical root nor a redirected ancestor may be
    // canonicalized into authority to create files in the target directory.
    let alias = vault.root.join("redirected-profile");
    symlink_dir(external.path(), &alias).unwrap();
    for path in [alias.clone(), alias.join("data")] {
        let redirected = McpAuthVault::system(&LocalDataRoot::new(path), &f.store);
        assert_eq!(
            redirected.status(&f.binding),
            AuthorizationStatus::Unavailable
        );
        assert!(matches!(
            redirected.reserve(f.binding.clone(), &f.version),
            Err(ReserveError::OAuth(OAuthError::Storage))
        ));
    }
    assert_eq!(fs::read_dir(external.path()).unwrap().count(), 0);
    fs::remove_dir(&alias).unwrap();

    let locks = vault.root.join("mcp-oauth-locks");
    symlink_dir(external.path(), &locks).unwrap();
    assert_eq!(vault.status(&f.binding), AuthorizationStatus::Unavailable);
    assert!(matches!(
        vault.reserve(f.binding.clone(), &f.version),
        Err(ReserveError::OAuth(OAuthError::Storage))
    ));
    fs::remove_dir(&locks).unwrap();

    let records = vault.root.join("mcp-oauth-records");
    symlink_dir(external.path(), &records).unwrap();
    assert_eq!(
        vault.storage.put(&id, b"synthetic"),
        Err(OAuthError::Storage)
    );
    assert_eq!(fs::read_dir(external.path()).unwrap().count(), 0);
    fs::remove_dir(&records).unwrap();

    fs::create_dir(&records).unwrap();
    let outside_file = external.path().join("elsewhere");
    fs::write(&outside_file, b"must not change").unwrap();
    symlink_file(&outside_file, records.join(format!("{id}.dpapi"))).unwrap();
    assert_eq!(vault.storage.clear(&id), Err(OAuthError::Storage));
    assert_eq!(
        vault.storage.put(&id, b"synthetic"),
        Err(OAuthError::Storage)
    );
    assert_eq!(fs::read(&outside_file).unwrap(), b"must not change");
}
