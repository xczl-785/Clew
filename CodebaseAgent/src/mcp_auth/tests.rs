use super::*;
use crate::config_store::ConfigStoreErrorKind;
use crate::mcp_management::{self, Destination, Edit, OAuthDestination};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    sync::{
        Mutex,
        atomic::{AtomicUsize, Ordering},
    },
};

#[derive(Default)]
struct Memory {
    records: Mutex<BTreeMap<String, Vec<u8>>>,
    reads: AtomicUsize,
    clears: AtomicUsize,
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
        self.records.lock().unwrap().remove(name);
        Ok(())
    }
}

#[cfg(target_os = "macos")]
struct Fixture {
    _temp: tempfile::TempDir,
    store: ConfigStore,
    vault: McpAuthVault,
    memory: Arc<Memory>,
    binding: OAuthBinding,
    version: String,
}
#[cfg(target_os = "macos")]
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
        serde_json::from_value(json!({
            "binding": self.binding, "issuer":"https://issuer.example.test/tenant",
            "client_id":"fixture-public", "token_endpoint":"https://issuer.example.test/token",
            "access":access, "refresh":"SYNTHETIC_ROTATION_SECRET", "expires_at":expires_at,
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

#[cfg(target_os = "macos")]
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

#[cfg(target_os = "macos")]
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

#[cfg(target_os = "macos")]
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
    competing.permissions.mode = codebase_agent::approvals::ApprovalMode::Auto;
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

#[cfg(target_os = "macos")]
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
