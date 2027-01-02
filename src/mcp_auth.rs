//! Local authorization owner. The platform vault stores one bounded opaque
//! record per (data root, configuration, server). Coordination files contain
//! no keys, native account identifiers, endpoint data, codes, or tokens.
use crate::{
    config_store::ConfigStore,
    credentials::{CredentialStore, SystemCredentials},
};
use clew::{
    TurnCancellation,
    local_data_root::LocalDataRoot,
    mcp::{
        McpOwner, McpServerConfig, McpTransport,
        oauth::{
            OAuthAccess, OAuthAuthContext, OAuthBinding, OAuthClient, OAuthError, OAuthGrant,
            OAuthRejection,
        },
    },
    plugins::{self, AuthKind},
};
use futures::future::BoxFuture;
use serde::{Deserialize, Serialize};
use std::{
    path::PathBuf,
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

mod github;
mod google;
#[cfg(test)]
pub(crate) mod test_storage;
pub(crate) use github::is_github_device;

#[cfg(windows)]
#[path = "mcp_auth/windows_native.rs"]
mod windows_native;
use std::fs::File;
#[cfg(not(windows))]
use std::{
    fs::{self, OpenOptions},
    io::Write,
    path::Path,
};
#[cfg(windows)]
use windows_native::NativeRecords;

const MAX_RECORD_BYTES: usize = 64 * 1024;
const RENEW_EARLY: u64 = 20;
const REFRESH_WAIT: Duration = Duration::from_secs(12);

trait ProtectedRecords: Send + Sync {
    fn get(&self, name: &str) -> Result<Option<Vec<u8>>, OAuthError>;
    fn put(&self, name: &str, value: &[u8]) -> Result<(), OAuthError>;
    fn clear(&self, name: &str) -> Result<(), OAuthError>;
}
#[cfg(not(windows))]
struct NativeRecords {
    root: PathBuf,
}
#[cfg(not(windows))]
impl NativeRecords {
    #[cfg(target_os = "macos")]
    fn use_existing_keychain(&self) -> Result<bool, OAuthError> {
        use clew::protected_store::StorageMode;
        // Keep existing native records and their service name intact. Honor
        // only the user's explicit file choice, shared by other local stores.
        Ok(StorageMode::from_environment().map_err(|_| OAuthError::Storage)? != StorageMode::File)
    }

    fn store(&self) -> Result<clew::protected_store::ProtectedStore, OAuthError> {
        #[cfg(target_os = "macos")]
        return Ok(clew::protected_store::ProtectedStore::new(
            self.root.join("credentials"),
            clew::protected_store::StorageMode::File,
        ));
        #[cfg(not(target_os = "macos"))]
        clew::protected_store::ProtectedStore::from_environment(self.root.join("credentials"))
            .map_err(|_| OAuthError::Storage)
    }
}
#[cfg(not(windows))]
impl ProtectedRecords for NativeRecords {
    fn get(&self, name: &str) -> Result<Option<Vec<u8>>, OAuthError> {
        #[cfg(target_os = "macos")]
        if self.use_existing_keychain()? {
            return crate::credentials::mcp_read(name).map_err(|_| OAuthError::Storage);
        }
        {
            self.store()?
                .read("mcp-oauth", name)
                .map_err(|_| OAuthError::Storage)
        }
    }
    fn put(&self, name: &str, value: &[u8]) -> Result<(), OAuthError> {
        #[cfg(target_os = "macos")]
        if self.use_existing_keychain()? {
            return crate::credentials::mcp_write(name, value).map_err(|_| OAuthError::Storage);
        }
        {
            self.store()?
                .write("mcp-oauth", name, value)
                .map_err(|_| OAuthError::Storage)
        }
    }
    fn clear(&self, name: &str) -> Result<(), OAuthError> {
        #[cfg(target_os = "macos")]
        if self.use_existing_keychain()? {
            return crate::credentials::mcp_clear(name).map_err(|_| OAuthError::Storage);
        }
        {
            self.store()?
                .delete("mcp-oauth", name)
                .map_err(|_| OAuthError::Storage)
        }
    }
}

const GRANT_BITS: u32 = 32;

#[derive(Clone, Copy, Default, Serialize, Deserialize)]
struct Fence {
    registration: u32,
    protected_present: bool,
    /// Hash of the previously confirmed ordinary config version (never a
    /// credential address). Persisted only during the config commit fence.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pending: Option<[u8; 32]>,
    /// Non-secret digest of exactly one observed rejected managed credential.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    rejected_bearer: Option<[u8; 32]>,
}
impl Fence {
    fn blank(self) -> Record {
        Record {
            epoch: u64::from(self.registration) << GRANT_BITS,
            phase: Phase::SignedOut,
        }
    }
    fn matches(self, record: &Record) -> bool {
        record.epoch >> GRANT_BITS == u64::from(self.registration)
    }
}

#[derive(Default, Serialize, Deserialize)]
struct Record {
    epoch: u64,
    phase: Phase,
}
#[derive(Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "state")]
enum Phase {
    #[default]
    SignedOut,
    PendingLogin,
    Ready {
        grant: OAuthGrant,
    },
    Refreshing {
        binding: OAuthBinding,
    },
    Reauthorization {
        binding: OAuthBinding,
    },
}
impl Record {
    fn advance(&self, phase: Phase) -> Result<Record, OAuthError> {
        let epoch = self.epoch.checked_add(1).ok_or(OAuthError::Storage)?;
        if epoch >> GRANT_BITS != self.epoch >> GRANT_BITS {
            return Err(OAuthError::Storage);
        }
        Ok(Record { epoch, phase })
    }
}

#[derive(Clone)]
pub(crate) struct McpAuthVault {
    root: PathBuf,
    #[cfg(windows)]
    root_identity: PathBuf,
    config: PathBuf,
    storage: Arc<dyn ProtectedRecords>,
    // Temporary explicit discovery/authentication of one saved, versioned
    // external service. The ordinary runtime vault never has this grant.
    external_probe: Option<ExternalProbe>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum AuthorizationStatus {
    SignedOut,
    Authorized,
    ReauthorizationRequired,
    Unavailable,
}
struct AuthorizationLock {
    file: File,
}
enum RefreshFlight {
    Active,
    Idle { _guard: Option<AuthorizationLock> },
}

pub(crate) enum ReserveError {
    AlreadyAuthorized,
    OAuth(OAuthError),
}
impl From<OAuthError> for ReserveError {
    fn from(error: OAuthError) -> Self {
        Self::OAuth(error)
    }
}

pub(crate) struct DestinationChange<'a> {
    owner: &'a McpAuthVault,
    id: String,
    original: Fence,
    _lock: AuthorizationLock,
}
impl DestinationChange<'_> {
    pub(crate) fn finish(self, committed: bool) -> Result<(), OAuthError> {
        if committed {
            self.owner.retire_binding(&self.id, self.original)
        } else {
            self.owner.set_fence(&self.id, self.original)
        }
    }
}

#[derive(Clone)]
struct ExternalProbe {
    id: String,
    initial_revision: String,
    target_scope: Option<[u8; 32]>,
}
#[derive(Clone)]
pub(crate) struct LoginTicket {
    binding: OAuthBinding,
    target_scope: [u8; 32],
    epoch: u64,
}
enum Access {
    Ready(OAuthAccess),
    Missing,
    Wait,
    Refresh {
        old: OAuthGrant,
        owner: McpOwner,
        epoch: u64,
        _flight: AuthorizationLock,
    },
}

fn revision_fingerprint(revision: &str) -> [u8; 32] {
    let bytes = ring::digest::digest(&ring::digest::SHA256, revision.as_bytes());
    bytes.as_ref().try_into().expect("SHA-256 size")
}

fn time_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
fn usable(grant: &OAuthGrant, correction: u64) -> bool {
    grant
        .expires_at()
        .is_none_or(|t| t > time_now().saturating_add(correction))
}
async fn blocking<T: Send + 'static>(
    op: impl FnOnce() -> Result<T, OAuthError> + Send + 'static,
) -> Result<T, OAuthError> {
    tokio::task::spawn_blocking(op)
        .await
        .map_err(|_| OAuthError::Storage)?
}

// Dropping a request waiter must not cancel a provider exchange or its
// durable commit. The provider clients bound their own network waits.
async fn owned_refresh<T: Send + 'static>(
    work: impl std::future::Future<Output = Result<T, OAuthError>> + Send + 'static,
) -> Result<T, OAuthError> {
    tokio::spawn(work).await.map_err(|_| OAuthError::Storage)?
}

impl McpAuthVault {
    pub(crate) const fn supported() -> bool {
        cfg!(any(target_os = "macos", target_os = "linux", windows))
    }

    pub(crate) fn system(root: &LocalDataRoot, store: &ConfigStore) -> Self {
        // Windows keeps the unresolved root for the no-follow directory
        // walk. Strip only a redundant verbatim prefix, not junctions.
        #[cfg(windows)]
        let root = dunce::simplified(root.path()).to_owned();
        #[cfg(not(windows))]
        let root = ConfigStore::new(root.path().join("mcp.oauth-v1"), None)
            .ok()
            .and_then(|s| s.path().parent().map(Path::to_owned))
            .filter(|path| path == root.path())
            .unwrap_or_else(|| root.path().to_owned());
        #[cfg(windows)]
        let storage = Arc::new(NativeRecords { root: root.clone() });
        #[cfg(windows)]
        let root_identity = windows_native::root_identity(&root);
        #[cfg(not(windows))]
        let storage = Arc::new(NativeRecords { root: root.clone() });
        #[cfg(test)]
        let storage = test_storage::for_root(&root).unwrap_or(storage);
        Self {
            root,
            #[cfg(windows)]
            root_identity,
            config: store.path().to_owned(),
            storage,
            external_probe: None,
        }
    }

    pub(crate) fn for_external_probe(mut self, id: &str, revision: &str) -> Self {
        let target_scope = self.target_scope(id, Some(revision)).ok();
        self.external_probe = Some(ExternalProbe {
            id: id.into(),
            initial_revision: revision.into(),
            target_scope,
        });
        self
    }

    fn external_authorized(
        &self,
        _snapshot: &crate::config_store::ConfigSnapshot,
        doc: &crate::app_config::ConfigFile,
        id: &str,
        owner: &str,
        row: &McpServerConfig,
    ) -> bool {
        let permitted = match &self.external_probe {
            Some(probe) => {
                id == probe.id
                    && probe.target_scope.is_some()
                    && Self::scope_for(doc, id).ok() == probe.target_scope
            }
            None => row.enabled,
        };
        permitted
            && crate::plugin_management::external_mcp_authority(
                doc,
                &LocalDataRoot::new(&self.root),
                owner,
                id,
            ) == Some(row)
    }

    fn scope_for(doc: &crate::app_config::ConfigFile, id: &str) -> Result<[u8; 32], OAuthError> {
        let row = doc.mcp.servers.get(id).ok_or(OAuthError::BindingChanged)?;
        let owner = match &row.owner {
            McpOwner::Manual => None,
            McpOwner::Plugin(owner) | McpOwner::ExternalPlugin(owner) => Some(owner),
        };
        let bytes = serde_json::to_vec(&(
            row,
            owner.and_then(|owner| doc.plugins.installed.get(owner)),
            owner.and_then(|owner| doc.plugins.external.get(owner)),
            owner.and_then(|owner| doc.plugins.cleanup.get(owner)),
        ))
        .map_err(|_| OAuthError::Storage)?;
        Ok(ring::digest::digest(&ring::digest::SHA256, &bytes)
            .as_ref()
            .try_into()
            .expect("SHA-256 size"))
    }
    fn target_scope(&self, id: &str, revision: Option<&str>) -> Result<[u8; 32], OAuthError> {
        let snapshot = ConfigStore::new(&self.config, None)
            .map_err(|_| OAuthError::Storage)?
            .load_unobserved()
            .map_err(|_| OAuthError::Storage)?;
        if revision.is_some_and(|at| snapshot.desktop_revision() != at) {
            return Err(OAuthError::BindingChanged);
        }
        Self::scope_for(
            snapshot
                .document
                .as_ref()
                .map_err(|_| OAuthError::Storage)?,
            id,
        )
    }
    pub(crate) fn login_current(&self, ticket: &LoginTicket) -> Result<(), OAuthError> {
        self.validate(&ticket.binding, None)?;
        if self.target_scope(ticket.binding.server_id(), None)? != ticket.target_scope {
            return Err(OAuthError::BindingChanged);
        }
        let base = self.read(ticket.binding.server_id())?;
        if base.epoch != ticket.epoch || !matches!(base.phase, Phase::PendingLogin) {
            return Err(OAuthError::BindingChanged);
        }
        Ok(())
    }

    fn label(&self, kind: &str, id: &str) -> String {
        // The lock digest is intentionally not the native secret item's address.
        let mut digest = ring::digest::Context::new(&ring::digest::SHA256);
        #[cfg(windows)]
        let root = &self.root_identity;
        #[cfg(not(windows))]
        let root = &self.root;
        for component in [
            kind.as_bytes(),
            root.as_os_str().as_encoded_bytes(),
            self.config.as_os_str().as_encoded_bytes(),
            id.as_bytes(),
        ] {
            digest.update(&(component.len() as u64).to_le_bytes());
            digest.update(component);
        }
        digest
            .finish()
            .as_ref()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect()
    }
    fn bearer_binding(&self, id: &str, endpoint: &str) -> String {
        self.label("protected-static-bearer-v1", &format!("{id}\0{endpoint}"))
    }

    pub(crate) fn create_bearer(
        &self,
        id: &str,
        endpoint: &str,
        secret: &str,
    ) -> Result<String, OAuthError> {
        OAuthAccess::new(secret, 0)?;
        SystemCredentials
            .create_mcp_bearer(&format!("{}:{secret}", self.bearer_binding(id, endpoint)))
            .map_err(|_| OAuthError::Storage)
    }
    pub(crate) fn clear_bearer(
        &self,
        id: &str,
        endpoint: &str,
        reference: &str,
    ) -> Result<(), OAuthError> {
        if is_github_device(reference) {
            return self.clear_device(id, endpoint, reference);
        }
        if !reference.starts_with("mcp-bearer-") {
            return Err(OAuthError::InvalidConfiguration);
        }
        let Some(secret) = SystemCredentials
            .read(reference)
            .map_err(|_| OAuthError::Storage)?
        else {
            return Ok(());
        };
        if !secret
            .split_once(':')
            .is_some_and(|(scope, _)| scope == self.bearer_binding(id, endpoint))
        {
            return Err(OAuthError::BindingChanged);
        }
        SystemCredentials
            .delete(reference)
            .map_err(|_| OAuthError::Storage)
    }

    fn resolve_bearer(
        &self,
        id: &str,
        url: &url::Url,
        reference: &str,
    ) -> Result<Option<OAuthAccess>, OAuthError> {
        if !reference.starts_with("mcp-bearer-") {
            return Err(OAuthError::InvalidConfiguration);
        }
        let store = ConfigStore::new(self.config.clone(), None).map_err(|_| OAuthError::Storage)?;
        let snap = store.load_unobserved().map_err(|_| OAuthError::Storage)?;
        let doc = snap.document.as_ref().map_err(|_| OAuthError::Storage)?;
        let current = doc
            .mcp
            .servers
            .get(id)
            .filter(|server| {
                let admitted = match &server.owner {
                    McpOwner::ExternalPlugin(owner) => {
                        self.external_authorized(&snap, doc, id, owner, server)
                    }
                    McpOwner::Plugin(owner) => {
                        self.external_probe.is_none()
                            && server.enabled
                            && plugins::by_server(id).is_some_and(|plugin| {
                                plugin.id == owner && plugin.auth == AuthKind::OptionalKey
                            })
                    }
                    McpOwner::Manual => self.external_probe.is_none() && server.enabled,
                };
                admitted
                    && matches!(&server.transport,McpTransport::BearerHttp(saved) if saved == reference)
                    && url::Url::parse(&server.url).is_ok_and(|saved| &saved == url)
            })
            .ok_or(OAuthError::BindingChanged)?;
        if !current.owner.is_manual() && self.is_bearer_rejected(id, url.as_str(), reference)? {
            return Err(OAuthError::Required);
        }
        let Some(secret) = SystemCredentials
            .read(reference)
            .map_err(|_| OAuthError::Storage)?
        else {
            return Ok(None);
        };
        let Some((scope, token)) = secret.split_once(':') else {
            return Err(OAuthError::Storage);
        };
        if scope != self.bearer_binding(id, url.as_str()) {
            return Err(OAuthError::BindingChanged);
        }
        OAuthAccess::new(token, 0).map(Some)
    }

    fn rejected_bearer_digest(&self, id: &str, endpoint: &str, reference: &str) -> [u8; 32] {
        revision_fingerprint(&format!(
            "{}:{reference}",
            self.bearer_binding(id, endpoint)
        ))
    }

    fn is_bearer_rejected(
        &self,
        id: &str,
        endpoint: &str,
        reference: &str,
    ) -> Result<bool, OAuthError> {
        Ok(self.fence(id)?.rejected_bearer
            == Some(self.rejected_bearer_digest(id, endpoint, reference)))
    }

    pub(crate) fn bearer_rejected(&self, id: &str, endpoint: &str, reference: &str) -> bool {
        if is_github_device(reference) {
            return self
                .device_rejected(id, endpoint, reference)
                .unwrap_or(false);
        }
        self.is_bearer_rejected(id, endpoint, reference)
            .unwrap_or(false)
    }

    fn managed_server(&self, id: &str, auth: AuthKind) -> Result<McpServerConfig, OAuthError> {
        let store = ConfigStore::new(&self.config, None).map_err(|_| OAuthError::Storage)?;
        let snapshot = store.load_unobserved().map_err(|_| OAuthError::Storage)?;
        let doc = snapshot
            .document
            .as_ref()
            .map_err(|_| OAuthError::Storage)?;
        let row = doc.mcp.servers.get(id).ok_or(OAuthError::BindingChanged)?;
        let admitted = match &row.owner {
            McpOwner::ExternalPlugin(owner) => {
                self.external_authorized(&snapshot, doc, id, owner, row)
            }
            McpOwner::Plugin(owner) => {
                self.external_probe.is_none()
                    && plugins::by_server(id).is_some_and(|plugin| {
                        plugin.id == owner
                            && doc.plugins.enabled(owner)
                            && row.enabled
                            && row.url == plugin.endpoint
                            && plugin.auth == auth
                    })
            }
            McpOwner::Manual => false,
        };
        // Each caller checks the exact transport and reference against the
        // request it sent. A device grant and a static key both use BearerHttp.
        if !admitted {
            return Err(OAuthError::BindingChanged);
        }
        Ok(row.clone())
    }

    fn mark_bearer_rejected(
        &self,
        id: &str,
        url: &url::Url,
        reference: &str,
    ) -> Result<(), OAuthError> {
        let _state = self.lock(id, "state-lock-v1")?.ok_or(OAuthError::Storage)?;
        let row = self.managed_server(id, AuthKind::OptionalKey)?;
        if row.url != url.as_str()
            || !matches!(&row.transport, McpTransport::BearerHttp(current) if current == reference)
            || !reference.starts_with("mcp-bearer-")
        {
            return Err(OAuthError::BindingChanged);
        }
        let mut fence = self.fence(id)?;
        if fence.pending.is_some() {
            return Err(OAuthError::BindingChanged);
        }
        let rejected = Some(self.rejected_bearer_digest(id, &row.url, reference));
        if fence.rejected_bearer == rejected {
            return Ok(());
        }
        fence.rejected_bearer = rejected;
        self.set_fence(id, fence)
    }

    fn mark_grant_rejected(
        &self,
        binding: &OAuthBinding,
        access: &OAuthAccess,
    ) -> Result<(), OAuthError> {
        let id = binding.server_id();
        let _state = self.lock(id, "state-lock-v1")?.ok_or(OAuthError::Storage)?;
        self.validate(binding, None)?;
        let mut base = self.read(id)?;
        let Phase::Ready { grant } = &mut base.phase else {
            return Ok(());
        };
        if base.epoch != access.grant_epoch()
            || grant.binding() != binding
            || !access.matches_token(grant.access_token())
        {
            return Ok(()); // A late rejection cannot expire a newer rotated token.
        }
        if grant.refresh_token().is_some() {
            grant.expire_access();
            return self.write(id, &base);
        }
        self.write(
            id,
            &base.advance(Phase::Reauthorization {
                binding: binding.clone(),
            })?,
        )
    }

    fn record_name(&self, id: &str) -> String {
        self.label("protected-record-v1", id)
    }

    #[cfg(not(windows))]
    fn open_lock_file(
        &self,
        id: &str,
        purpose: &str,
        create: bool,
    ) -> Result<Option<AuthorizationLock>, OAuthError> {
        if !self.root.is_absolute() || fs::symlink_metadata(&self.root).is_ok_and(|m| !m.is_dir()) {
            return Err(OAuthError::Storage);
        }
        let dir = self.root.join("mcp-oauth-locks");
        // Create only on actual mutating authorization/refresh, never a summary read.
        if create {
            fs::create_dir_all(&self.root).map_err(|_| OAuthError::Storage)?;
            match fs::create_dir(&dir) {
                Ok(()) => {
                    #[cfg(unix)]
                    {
                        use std::os::unix::fs::PermissionsExt;
                        fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))
                            .map_err(|_| OAuthError::Storage)?;
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(_) => return Err(OAuthError::Storage),
            }
        }
        match fs::symlink_metadata(&dir) {
            Ok(meta)
                if meta.is_dir()
                    && fs::canonicalize(&dir).map_err(|_| OAuthError::Storage)? == dir => {}
            Err(error) if !create && error.kind() == std::io::ErrorKind::NotFound => {
                return Ok(None);
            }
            _ => return Err(OAuthError::Storage),
        }
        let path = dir.join(self.label(purpose, id));
        if fs::symlink_metadata(&path).is_ok_and(|m| !m.is_file()) {
            return Err(OAuthError::Storage);
        }
        let mut options = OpenOptions::new();
        options
            .read(true)
            .write(create)
            .create(create)
            .truncate(false);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let file = match options.open(&path) {
            Ok(file) => file,
            Err(error) if !create && error.kind() == std::io::ErrorKind::NotFound => {
                return Ok(None);
            }
            Err(_) => return Err(OAuthError::Storage),
        };
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            let actual = file.metadata().map_err(|_| OAuthError::Storage)?;
            let path = fs::symlink_metadata(&path).map_err(|_| OAuthError::Storage)?;
            if !path.is_file()
                || !actual.is_file()
                || actual.nlink() != 1
                || (actual.dev(), actual.ino()) != (path.dev(), path.ino())
            {
                return Err(OAuthError::Storage);
            }
        }
        Ok(Some(AuthorizationLock { file }))
    }

    #[cfg(windows)]
    fn open_lock_file(
        &self,
        id: &str,
        purpose: &str,
        create: bool,
    ) -> Result<Option<AuthorizationLock>, OAuthError> {
        let Some(directory) =
            windows_native::GuardedDirectory::open(&self.root, "mcp-oauth-locks", create)?
        else {
            return Ok(None);
        };
        let path = directory.path.join(self.label(purpose, id));
        Ok(windows_native::open_lock(&path, create)?.map(|file| AuthorizationLock { file }))
    }

    fn lock(&self, id: &str, purpose: &str) -> Result<Option<AuthorizationLock>, OAuthError> {
        let file = self
            .open_lock_file(id, purpose, true)?
            .ok_or(OAuthError::Storage)?;
        match file.file.try_lock() {
            Ok(()) => Ok(Some(file)),
            Err(std::fs::TryLockError::WouldBlock) => Ok(None),
            Err(_) => Err(OAuthError::Storage),
        }
    }

    fn refresh_flight(&self, id: &str) -> Result<RefreshFlight, OAuthError> {
        let Some(file) = self.open_lock_file(id, "refresh-lock-v1", false)? else {
            return Ok(RefreshFlight::Idle { _guard: None });
        };
        // Multiple status reads must not mistake one another for the exclusive
        // worker. Keep the shared guard to close the observation/write race.
        match file.file.try_lock_shared() {
            Ok(()) => Ok(RefreshFlight::Idle { _guard: Some(file) }),
            Err(std::fs::TryLockError::WouldBlock) => Ok(RefreshFlight::Active),
            Err(_) => Err(OAuthError::Storage),
        }
    }

    fn state_lock(&self, id: &str) -> Result<AuthorizationLock, OAuthError> {
        let lock = self.lock(id, "state-lock-v1")?.ok_or(OAuthError::Storage)?;
        if let Some(old) = self.fence(id)?.pending {
            let mut fence = self.fence(id)?;
            fence.pending = None;
            if self.revision_hash()? == old {
                self.set_fence(id, fence)?;
            } else {
                self.retire_binding(id, fence)?;
            }
        }
        Ok(lock)
    }
    #[cfg(any(not(windows), test))]
    fn fence_path(&self, id: &str) -> PathBuf {
        self.root
            .join("mcp-oauth-locks")
            .join(self.label("fence-v1", id))
    }
    #[cfg(not(windows))]
    fn fence(&self, id: &str) -> Result<Fence, OAuthError> {
        let path = self.fence_path(id);
        let parent = path.parent().ok_or(OAuthError::Storage)?;
        match fs::symlink_metadata(parent) {
            Ok(m) if m.is_dir() && fs::canonicalize(parent).ok().as_deref() == Some(parent) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Ok(Fence::default());
            }
            _ => return Err(OAuthError::Storage),
        }
        let meta = match fs::symlink_metadata(&path) {
            Ok(meta) if meta.is_file() && meta.len() <= 512 => meta,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Ok(Fence::default());
            }
            _ => return Err(OAuthError::Storage),
        };
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            if meta.nlink() != 1 {
                return Err(OAuthError::Storage);
            }
        }
        let bytes = fs::read(&path).map_err(|_| OAuthError::Storage)?;
        if bytes.len() > 512 {
            return Err(OAuthError::Storage);
        }
        serde_json::from_slice(&bytes).map_err(|_| OAuthError::Storage)
    }
    #[cfg(windows)]
    fn fence(&self, id: &str) -> Result<Fence, OAuthError> {
        let Some(dir) =
            windows_native::GuardedDirectory::open(&self.root, "mcp-oauth-locks", false)?
        else {
            return Ok(Fence::default());
        };
        let path = dir.path.join(self.label("fence-v1", id));
        match windows_native::read_file(&path, 512)? {
            Some(bytes) => serde_json::from_slice(&bytes).map_err(|_| OAuthError::Storage),
            None => Ok(Fence::default()),
        }
    }

    #[cfg(not(windows))]
    fn set_fence(&self, id: &str, fence: Fence) -> Result<(), OAuthError> {
        let path = self.fence_path(id);
        let scratch = path.with_extension("stage");
        if let Ok(meta) = fs::symlink_metadata(&scratch) {
            if !meta.is_file() {
                return Err(OAuthError::Storage);
            }
            fs::remove_file(&scratch).map_err(|_| OAuthError::Storage)?;
        }
        let mut options = OpenOptions::new();
        options.create_new(true).write(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(&scratch).map_err(|_| OAuthError::Storage)?;
        let bytes = serde_json::to_vec(&fence).map_err(|_| OAuthError::Storage)?;
        file.write_all(&bytes)
            .and_then(|_| file.sync_all())
            .map_err(|_| OAuthError::Storage)?;
        fs::rename(&scratch, &path).map_err(|_| OAuthError::Storage)?;
        #[cfg(unix)]
        File::open(path.parent().ok_or(OAuthError::Storage)?)
            .and_then(|parent| parent.sync_all())
            .map_err(|_| OAuthError::Storage)?;
        Ok(())
    }

    #[cfg(windows)]
    fn set_fence(&self, id: &str, fence: Fence) -> Result<(), OAuthError> {
        let dir = windows_native::GuardedDirectory::open(&self.root, "mcp-oauth-locks", false)?
            .ok_or(OAuthError::Storage)?;
        let path = dir.path.join(self.label("fence-v1", id));
        let bytes = serde_json::to_vec(&fence).map_err(|_| OAuthError::Storage)?;
        windows_native::atomic_replace(&dir, &path, &bytes)
    }

    fn revision_hash(&self) -> Result<[u8; 32], OAuthError> {
        let store = ConfigStore::new(&self.config, None).map_err(|_| OAuthError::Storage)?;
        let snapshot = store.load_unobserved().map_err(|_| OAuthError::Storage)?;
        if snapshot.document.is_err() {
            return Err(OAuthError::Storage);
        }
        Ok(revision_fingerprint(&snapshot.desktop_revision()))
    }

    /// A cooperating config writer holds this service lock from the durable
    /// prepare marker through CAS. Abort restores the old grant; a successful
    /// edit advances only the affected registration before any later grant.
    pub(crate) fn prepare_destination(
        &self,
        id: &str,
        expected: &str,
    ) -> Result<DestinationChange<'_>, OAuthError> {
        let lock = self.state_lock(id)?;
        if self.revision_hash()? != revision_fingerprint(expected) {
            return Err(OAuthError::BindingChanged);
        }
        self.prepare_destination_locked(id, expected, lock)
    }

    /// Changing an external HTTP service away from OAuth requires its exact
    /// grant to have been disconnected first. Check/erase under the same
    /// authorization lane held through the caller's config CAS.
    pub(crate) fn prepare_external_destination(
        &self,
        binding: &OAuthBinding,
        revision: &str,
    ) -> Result<DestinationChange<'_>, OAuthError> {
        let id = binding.server_id();
        self.require_external_scope(id, revision)?;
        let lock = self.state_lock(id)?;
        self.validate(binding, Some(revision))?;
        let fence = self.fence(id)?;
        if fence.protected_present {
            return Err(OAuthError::Required);
        }
        if fence.registration != 0 && Self::supported() {
            // A previous native delete may have failed after logical retirement.
            // Do not publish a new authentication mode until that lane is clean.
            self.storage.clear(&self.record_name(id))?;
        }
        self.prepare_destination_locked(id, revision, lock)
    }

    fn prepare_destination_locked(
        &self,
        id: &str,
        expected: &str,
        lock: AuthorizationLock,
    ) -> Result<DestinationChange<'_>, OAuthError> {
        let original = self.fence(id)?;
        if original.registration == u32::MAX {
            return Err(OAuthError::Storage);
        }
        self.set_fence(
            id,
            Fence {
                pending: Some(revision_fingerprint(expected)),
                ..original
            },
        )?;
        Ok(DestinationChange {
            owner: self,
            id: id.into(),
            original,
            _lock: lock,
        })
    }

    fn advance_retirement(&self, id: &str, old: Fence) -> Result<(), OAuthError> {
        self.set_fence(
            id,
            Fence {
                registration: old.registration.checked_add(1).ok_or(OAuthError::Storage)?,
                protected_present: false,
                pending: None,
                rejected_bearer: None,
            },
        )
    }

    fn retire_binding(&self, id: &str, old: Fence) -> Result<(), OAuthError> {
        self.advance_retirement(id, old)?;
        // Logical authorization is already retired even if the private store
        // has become inaccessible. Never advertise remote revocation or a
        // guaranteed physical erase on native errors.
        if old.protected_present && self.storage.clear(&self.record_name(id)).is_err() {
            tracing::warn!(event = "mcp_oauth_protected_cleanup_unconfirmed");
        }
        Ok(())
    }
    fn read(&self, id: &str) -> Result<Record, OAuthError> {
        let fence = self.fence(id)?;
        if let Some(previous) = fence.pending
            && self.revision_hash()? != previous
        {
            return Err(OAuthError::BindingChanged);
        }
        // A configured OAuth endpoint with no local grant has no business
        // opening the native credential store (including isolated Dev runs).
        if !fence.protected_present {
            return Ok(fence.blank());
        }
        let Some(mut bytes) = self.storage.get(&self.record_name(id))? else {
            return Err(OAuthError::Storage);
        };
        let decoded: Result<Record, _> = if bytes.len() <= MAX_RECORD_BYTES {
            serde_json::from_slice(&bytes).map_err(|_| OAuthError::Storage)
        } else {
            Err(OAuthError::Storage)
        };
        bytes.fill(0);
        let record = decoded?;
        if !fence.matches(&record) {
            return Err(OAuthError::BindingChanged);
        }
        Ok(record)
    }
    fn write(&self, id: &str, state: &Record) -> Result<(), OAuthError> {
        let mut fence = self.fence(id)?;
        if !fence.matches(state) {
            return Err(OAuthError::BindingChanged);
        }
        let mut bytes = serde_json::to_vec(state).map_err(|_| OAuthError::Storage)?;
        let result = if bytes.len() <= MAX_RECORD_BYTES {
            self.storage.put(&self.record_name(id), &bytes)
        } else {
            Err(OAuthError::Storage)
        };
        bytes.fill(0);
        result?;
        if !fence.protected_present {
            fence.protected_present = true;
            self.set_fence(id, fence)?;
        }
        Ok(())
    }

    fn validate(
        &self,
        binding: &OAuthBinding,
        version: Option<&str>,
    ) -> Result<McpOwner, OAuthError> {
        let store = ConfigStore::new(&self.config, None).map_err(|_| OAuthError::BindingChanged)?;
        let snapshot = store.load_unobserved().map_err(|_| OAuthError::Storage)?;
        if version.is_some_and(|expected| snapshot.desktop_revision() != expected) {
            return Err(OAuthError::BindingChanged);
        }
        let doc = snapshot
            .document
            .as_ref()
            .map_err(|_| OAuthError::BindingChanged)?;
        let server = doc
            .mcp
            .servers
            .get(binding.server_id())
            .ok_or(OAuthError::BindingChanged)?;
        let admitted = match &server.owner {
            McpOwner::ExternalPlugin(owner) => {
                self.external_authorized(&snapshot, doc, binding.server_id(), owner, server)
            }
            _ => self.external_probe.is_none(),
        };
        if !admitted
            || OAuthBinding::for_server(binding.server_id(), server)?.as_ref() != Some(binding)
        {
            return Err(OAuthError::BindingChanged);
        }
        Ok(server.owner.clone())
    }
    pub(crate) fn status(&self, binding: &OAuthBinding) -> AuthorizationStatus {
        if !Self::supported() {
            return AuthorizationStatus::Unavailable;
        }
        self.read_status(binding)
            .unwrap_or(AuthorizationStatus::Unavailable)
    }

    fn read_status(&self, binding: &OAuthBinding) -> Result<AuthorizationStatus, OAuthError> {
        let id = binding.server_id();
        let first = self.read(id)?.phase;
        let (phase, refresh) = if matches!(&first, Phase::Refreshing { binding: prior } if prior == binding)
        {
            let refresh = self.refresh_flight(id)?;
            // A refresh may have committed or been retired since the first read.
            (self.read(id)?.phase, Some(refresh))
        } else {
            (first, None)
        };
        Ok(match phase {
            Phase::Ready { grant } if grant.binding() == binding => {
                if usable(&grant, 0) || grant.refresh_token().is_some() {
                    AuthorizationStatus::Authorized
                } else {
                    AuthorizationStatus::ReauthorizationRequired
                }
            }
            Phase::Refreshing { binding: prior } if &prior == binding => {
                if matches!(refresh, Some(RefreshFlight::Active)) {
                    AuthorizationStatus::Authorized
                } else {
                    AuthorizationStatus::ReauthorizationRequired
                }
            }
            Phase::Reauthorization { binding: prior } if &prior == binding => {
                AuthorizationStatus::ReauthorizationRequired
            }
            _ => AuthorizationStatus::SignedOut,
        })
    }

    pub(crate) fn reserve(
        &self,
        binding: OAuthBinding,
        revision: &str,
    ) -> Result<LoginTicket, ReserveError> {
        let id = binding.server_id();
        // Do not grab the state lock just to reject an actively running
        // refresh; that lock is needed by the worker to persist its new grant.
        let refresh = self.refresh_flight(id)?;
        if matches!(refresh, RefreshFlight::Active) {
            self.validate(&binding, Some(revision))?;
            if matches!(&self.read(id)?.phase, Phase::Refreshing { binding: prior } if prior == &binding)
            {
                return Err(ReserveError::AlreadyAuthorized);
            }
        }
        let _state = self.state_lock(id)?;
        self.validate(&binding, Some(revision))?;
        let base = self.read(id)?;
        // Reprobe if no file existed initially or an earlier flight was just
        // settling, keeping the shared guard until the pending login is saved.
        let _flight_guard = match &base.phase {
            Phase::Ready { grant }
                if grant.binding() == &binding
                    && (usable(grant, 0) || grant.refresh_token().is_some()) =>
            {
                return Err(ReserveError::AlreadyAuthorized);
            }
            Phase::Refreshing { binding: prior } if prior == &binding => {
                let refresh = match refresh {
                    held @ RefreshFlight::Idle { _guard: Some(_) } => held,
                    _ => self.refresh_flight(id)?,
                };
                if matches!(refresh, RefreshFlight::Active) {
                    return Err(ReserveError::AlreadyAuthorized);
                }
                Some(refresh)
            }
            _ => None,
        };
        // An abandoned Refreshing record contains only its binding, not the
        // possibly consumed refresh token. Start fresh authorization.
        let target_scope = self.target_scope(id, Some(revision))?;
        let pending = base.advance(Phase::PendingLogin)?;
        self.write(id, &pending)?;
        Ok(LoginTicket {
            binding,
            target_scope,
            epoch: pending.epoch,
        })
    }
    pub(crate) fn abandon(&self, ticket: &LoginTicket) -> Result<(), OAuthError> {
        let id = ticket.binding.server_id();
        let _state = self.state_lock(id)?;
        let base = self.read(id)?;
        if base.epoch == ticket.epoch && matches!(base.phase, Phase::PendingLogin) {
            self.retire_binding(id, self.fence(id)?)?;
        }
        Ok(())
    }
    pub(crate) fn install(
        &self,
        ticket: &LoginTicket,
        grant: OAuthGrant,
        cancel: &TurnCancellation,
    ) -> Result<(), OAuthError> {
        let id = ticket.binding.server_id();
        let _state = self.state_lock(id)?;
        if cancel.is_cancelled() {
            return Err(OAuthError::Cancelled);
        }
        self.login_current(ticket)?;
        let base = self.read(id)?;
        if base.epoch != ticket.epoch
            || !matches!(base.phase, Phase::PendingLogin)
            || grant.binding() != &ticket.binding
        {
            return Err(OAuthError::BindingChanged);
        }
        self.write(id, &base.advance(Phase::Ready { grant })?)
    }
    pub(crate) fn logout(&self, binding: &OAuthBinding, revision: &str) -> Result<(), OAuthError> {
        let id = binding.server_id();
        let _state = self.state_lock(id)?;
        self.validate(binding, Some(revision))?;
        let fence = self.fence(id)?;
        if !fence.protected_present {
            return Ok(());
        }
        self.retire_binding(id, fence)
    }

    /// Explicit disconnect of a saved external OAuth service. A native
    /// deletion failure is visible and retriable even after logical retirement.
    pub(crate) fn disconnect_external_oauth(
        &self,
        binding: &OAuthBinding,
        revision: &str,
    ) -> Result<(), OAuthError> {
        let id = binding.server_id();
        self.require_external_scope(id, revision)?;
        // Same writer lane: recover a previously abandoned config fence only
        // after its owner has released the state lock.
        let _state = self.state_lock(id)?;
        self.validate(binding, Some(revision))?;
        let fence = self.fence(id)?;
        if fence.protected_present {
            let record = self.read(id)?;
            if Self::record_binding(&record).is_some_and(|old| old != binding) {
                return Err(OAuthError::BindingChanged);
            }
            self.advance_retirement(id, fence)?;
        }
        if (fence.protected_present || fence.registration != 0) && Self::supported() {
            self.storage.clear(&self.record_name(id))?;
        }
        Ok(())
    }

    fn require_external_scope(&self, id: &str, revision: &str) -> Result<(), OAuthError> {
        self.external_probe
            .as_ref()
            .filter(|probe| probe.id == id && probe.initial_revision == revision)
            .map(|_| ())
            .ok_or(OAuthError::BindingChanged)
    }

    fn record_binding(record: &Record) -> Option<&OAuthBinding> {
        match &record.phase {
            Phase::Ready { grant } => Some(grant.binding()),
            Phase::Refreshing { binding } | Phase::Reauthorization { binding } => Some(binding),
            Phase::SignedOut | Phase::PendingLogin => None,
        }
    }

    /// Finish local cleanup only after the owning plugin has removed its
    /// saved MCP row. Never clear a new/manual row using the same ID.
    pub(crate) fn purge_retired_plugin_oauth(&self, id: &str) -> Result<(), OAuthError> {
        if !plugins::by_server(id).is_some_and(|plugin| plugin.auth == AuthKind::Oauth) {
            return Err(OAuthError::InvalidConfiguration);
        }
        self.purge_unbound_oauth(id, None)
    }

    pub(crate) fn purge_external_plugin_oauth(
        &self,
        plugin_id: &str,
        id: &str,
        endpoint: &str,
    ) -> Result<(), OAuthError> {
        self.purge_unbound_oauth(id, Some((plugin_id, endpoint)))
    }

    fn purge_unbound_oauth(
        &self,
        id: &str,
        external: Option<(&str, &str)>,
    ) -> Result<(), OAuthError> {
        // Check the current row before the pending-fence recovery in
        // state_lock: that recovery can itself retire an authorization.
        let _state = self.lock(id, "state-lock-v1")?.ok_or(OAuthError::Storage)?;
        let store = ConfigStore::new(&self.config, None).map_err(|_| OAuthError::Storage)?;
        let snapshot = store.load_unobserved().map_err(|_| OAuthError::Storage)?;
        let doc = snapshot.document.map_err(|_| OAuthError::Storage)?;
        // A version switch can already have projected the same plugin's
        // replacement service. It cannot own this OAuth grant unless it uses OAuth.
        if let Some(row) = doc.mcp.servers.get(id)
            && !external.is_some_and(|(plugin, _)| {
                matches!(&row.owner, McpOwner::ExternalPlugin(owner) if owner == plugin)
                    && !matches!(row.transport, McpTransport::OAuthHttp(_))
            })
        {
            return Err(OAuthError::BindingChanged);
        }
        if let Some((plugin_id, endpoint)) = external
            && !doc.plugins.cleanup.get(plugin_id).is_some_and(|pending| {
                pending.external_credentials.iter().any(|credential| {
                    matches!(credential, plugins::ExternalCredential::OAuth { server_id, endpoint: retired }
                        if server_id == id && retired == endpoint)
                })
            })
        {
            return Err(OAuthError::BindingChanged);
        }
        let prior = self.fence(id)?;
        // With a protected record present, confirm the credential itself is
        // not attached to a different endpoint. The signed-out/no-record
        // retry still attempts exact deletion after an earlier fence advance.
        if let Some((_, endpoint)) = external
            && prior.protected_present
            && prior.pending.is_none()
        {
            let record = self.read(id)?;
            if Self::record_binding(&record).is_some_and(|binding| binding.resource() != endpoint) {
                return Err(OAuthError::BindingChanged);
            }
        }
        if prior.protected_present || prior.pending.is_some() {
            self.advance_retirement(id, prior)?;
        }
        // Retry exact deletion even if an earlier attempt already advanced the
        // fence. Uninstallation must not confuse logical retirement with erase.
        if Self::supported() {
            self.storage.clear(&self.record_name(id))?;
        }
        Ok(())
    }

    fn access_step(&self, binding: &OAuthBinding) -> Result<Access, OAuthError> {
        self.validate(binding, None)?;
        let id = binding.server_id();
        let fresh = |grant: &OAuthGrant| {
            grant.binding() == binding
                && usable(
                    grant,
                    if grant.refresh_token().is_some() {
                        RENEW_EARLY
                    } else {
                        0
                    },
                )
        };
        let base = self.read(id)?;
        match base.phase {
            Phase::Ready { ref grant } if fresh(grant) => {
                return OAuthAccess::new(grant.access_token(), base.epoch).map(Access::Ready);
            }
            Phase::Ready { ref grant }
                if grant.binding() == binding && grant.refresh_token().is_some() => {}
            Phase::Refreshing { binding: ref prior } if prior == binding => {}
            _ => return Ok(Access::Missing),
        }
        let Some(flight) = self.lock(id, "refresh-lock-v1")? else {
            return Ok(Access::Wait);
        };
        let _state = self.state_lock(id)?;
        let owner = self.validate(binding, None)?;
        let base = self.read(id)?;
        match base.phase {
            Phase::Ready { ref grant } if fresh(grant) => {
                OAuthAccess::new(grant.access_token(), base.epoch).map(Access::Ready)
            }
            Phase::Ready { ref grant }
                if grant.binding() == binding && grant.refresh_token().is_some() =>
            {
                Ok(Access::Refresh {
                    old: grant.clone(),
                    owner,
                    epoch: base.epoch,
                    _flight: flight,
                })
            }
            Phase::Refreshing { binding: ref prior } if prior == binding => {
                // Having acquired the refresh lock proves the previous owner has
                // disappeared. Its token-free crash marker has no grant to retry.
                self.write(
                    id,
                    &base.advance(Phase::Reauthorization {
                        binding: binding.clone(),
                    })?,
                )?;
                Err(OAuthError::Required)
            }
            _ => Ok(Access::Missing),
        }
    }

    fn claim_refresh(&self, old: &OAuthGrant, epoch: u64) -> Result<(), OAuthError> {
        let binding = old.binding();
        let id = binding.server_id();
        let _state = self.state_lock(id)?;
        self.validate(binding, None)?;
        let base = self.read(id)?;
        if base.epoch != epoch || !matches!(base.phase, Phase::Ready { ref grant } if grant == old)
        {
            return Err(OAuthError::BindingChanged);
        }
        // The exclusive flight lock owns renewal. Keep the previous grant
        // durable until a successful response or an explicit invalid_grant.
        Ok(())
    }

    fn finish_exchange(
        &self,
        old: OAuthGrant,
        epoch: u64,
        update: Result<OAuthGrant, OAuthError>,
        cancel: &TurnCancellation,
    ) -> Result<Option<OAuthAccess>, OAuthError> {
        let binding = old.binding().clone();
        match update {
            Err(e) if e != OAuthError::RefreshRejected => {
                // A lost response may mean rotation succeeded. Keep the pair for
                // the next serialized refresh, but don't dispatch with it now.
                let _state = self.state_lock(binding.server_id())?;
                self.validate(&binding, None)?;
                let base = self.read(binding.server_id())?;
                let Phase::Ready { grant } = base.phase else {
                    return Err(OAuthError::BindingChanged);
                };
                if base.epoch != epoch || grant.binding() != &binding {
                    return Err(OAuthError::BindingChanged);
                }
                if cancel.is_cancelled() {
                    return Err(OAuthError::Cancelled);
                }
                if e != OAuthError::RefreshUnconfirmed && usable(&grant, 0) {
                    OAuthAccess::new(grant.access_token(), epoch).map(Some)
                } else {
                    Err(e)
                }
            }
            result => self.settle_refresh(&binding, epoch, result, cancel),
        }
    }

    fn settle_refresh(
        &self,
        binding: &OAuthBinding,
        epoch: u64,
        candidate: Result<OAuthGrant, OAuthError>,
        cancel: &TurnCancellation,
    ) -> Result<Option<OAuthAccess>, OAuthError> {
        let id = binding.server_id();
        let _state = self.state_lock(id)?;
        self.validate(binding, None)?;
        let base = self.read(id)?;
        if base.epoch != epoch
            || !matches!(base.phase, Phase::Ready { ref grant } if grant.binding() == binding)
        {
            return Err(OAuthError::BindingChanged);
        }
        match candidate {
            Ok(grant) if grant.binding() == binding => {
                let access = OAuthAccess::new(grant.access_token(), base.epoch)?;
                // The issuer already confirmed rotation. A canceled operation
                // does not roll that back, and must not discard the new token.
                // Persist both tokens as one record before returning any access.
                self.write(
                    id,
                    &Record {
                        epoch: base.epoch,
                        phase: Phase::Ready { grant },
                    },
                )?;
                if cancel.is_cancelled() {
                    return Err(OAuthError::Cancelled);
                }
                Ok(Some(access))
            }
            rejected => {
                self.write(
                    id,
                    &base.advance(Phase::Reauthorization {
                        binding: binding.clone(),
                    })?,
                )?;
                Err(rejected.err().unwrap_or(OAuthError::Cancelled))
            }
        }
    }
}

impl OAuthAuthContext for McpAuthVault {
    fn google_current<'a>(&'a self, b: &'a clew::mcp::GoogleBinding) -> BoxFuture<'a, bool> {
        let db = self.clone();
        let binding = b.clone();
        Box::pin(async move {
            blocking(move || {
                Ok(db.selected_google(&binding).is_ok()
                    && db
                        .google_account()
                        .ok()
                        .flatten()
                        .and_then(|a| a.grant)
                        .is_some_and(|g| g.binding == binding))
            })
            .await
            .unwrap_or(false)
        })
    }
    fn google_access<'a>(
        &'a self,
        b: &'a clew::mcp::GoogleBinding,
        name: &'a str,
        rejected: Option<&'a str>,
    ) -> BoxFuture<'a, Result<String, OAuthError>> {
        Box::pin(self.google_token(b, name, rejected))
    }

    fn request_bearer<'a>(
        &'a self,
        id: &'a str,
        url: &'a url::Url,
        reference: &'a str,
    ) -> BoxFuture<'a, Result<Option<OAuthAccess>, OAuthError>> {
        if is_github_device(reference) {
            return Box::pin(self.device_access(id, url.as_str(), reference, true));
        }
        self.protected_bearer(id, url, reference)
    }

    fn protected_bearer<'a>(
        &'a self,
        id: &'a str,
        url: &'a url::Url,
        reference: &'a str,
    ) -> BoxFuture<'a, Result<Option<OAuthAccess>, OAuthError>> {
        if is_github_device(reference) {
            return Box::pin(self.device_access(id, url.as_str(), reference, false));
        }
        let owner = self.clone();
        let (id, url, reference) = (id.to_owned(), url.clone(), reference.to_owned());
        Box::pin(blocking(move || {
            owner.resolve_bearer(&id, &url, &reference)
        }))
    }

    fn access<'a>(
        &'a self,
        binding: &'a OAuthBinding,
        cancel: &'a TurnCancellation,
    ) -> BoxFuture<'a, Result<Option<OAuthAccess>, OAuthError>> {
        Box::pin(async move {
            let limit = tokio::time::Instant::now() + REFRESH_WAIT;
            let mut delay = Duration::from_millis(100);
            loop {
                if cancel.is_cancelled() {
                    return Err(OAuthError::Cancelled);
                }
                let db = self.clone();
                let key = binding.clone();
                match blocking(move || db.access_step(&key)).await? {
                    Access::Ready(access) => return Ok(Some(access)),
                    Access::Missing => return Ok(None),
                    Access::Wait => tokio::select! {
                        _ = cancel.cancelled() => return Err(OAuthError::Cancelled),
                        _ = tokio::time::sleep_until(limit) => return Err(OAuthError::Timeout),
                        _ = tokio::time::sleep(delay) => { delay = (delay * 2).min(Duration::from_secs(1)); },
                    },
                    Access::Refresh {
                        old,
                        owner,
                        epoch,
                        _flight,
                    } => {
                        let client = OAuthClient::for_binding(binding, &owner)?;
                        let db = self.clone();
                        let waiter = cancel.clone();
                        // Claim and exchange must live in the same owned task.
                        let work = async move {
                            let transaction = TurnCancellation::new();
                            let prepared = tokio::select! {
                                biased;
                                _ = waiter.cancelled() => return Err(OAuthError::Cancelled),
                                result = client.prepare_refresh(&old, &transaction) => result?,
                            };
                            let vault = db.clone();
                            let prior = old.clone();
                            blocking(move || vault.claim_refresh(&prior, epoch)).await?;
                            let update = prepared.send().await;
                            blocking(move || {
                                let _flight = _flight;
                                db.finish_exchange(old, epoch, update, &waiter)
                            })
                            .await
                        };
                        return tokio::select! {
                            _ = cancel.cancelled() => Err(OAuthError::Cancelled),
                            result = owned_refresh(work) => result,
                        };
                    }
                }
            }
        })
    }
    fn mark_rejected<'a>(&'a self, rejection: OAuthRejection<'a>) -> BoxFuture<'a, ()> {
        let db = self.clone();
        match rejection {
            OAuthRejection::Grant { binding, access } => {
                let (binding, access) = (binding.clone(), access.clone());
                Box::pin(async move {
                    let _ = blocking(move || db.mark_grant_rejected(&binding, &access)).await;
                })
            }
            OAuthRejection::Bearer {
                id,
                url,
                reference,
                access,
            } => {
                let (id, url, reference) = (id.to_owned(), url.clone(), reference.to_owned());
                let access = access.clone();
                Box::pin(async move {
                    let _ = blocking(move || {
                        if is_github_device(&reference) {
                            db.reject_device(&id, url.as_str(), &reference, &access)
                        } else {
                            db.mark_bearer_rejected(&id, &url, &reference)
                        }
                    })
                    .await;
                })
            }
        }
    }

    fn current<'a>(
        &'a self,
        binding: &'a OAuthBinding,
        grant_epoch: u64,
    ) -> BoxFuture<'a, Result<bool, OAuthError>> {
        Box::pin(async move {
            let db = self.clone();
            let binding = binding.clone();
            blocking(move || {
                match db.validate(&binding, None) {
                    Err(OAuthError::BindingChanged) => return Ok(false),
                    Err(error) => return Err(error),
                    Ok(_) => {}
                }
                let state = db.read(binding.server_id())?;
                let pinned = match state.phase {
                    Phase::Ready { grant } => grant.binding() == &binding,
                    Phase::Refreshing { binding: pinned } => pinned == binding,
                    _ => false,
                };
                Ok(state.epoch == grant_epoch && pinned)
            })
            .await
        })
    }
}

pub(crate) fn checked_browser_url(raw: &str) -> Result<url::Url, OAuthError> {
    if raw.len() > 16 * 1024 || raw.bytes().any(|b| b.is_ascii_control() || b == b'\\') {
        return Err(OAuthError::PolicyDenied);
    }
    let url = url::Url::parse(raw).map_err(|_| OAuthError::PolicyDenied)?;
    let loopback = match url.host() {
        Some(url::Host::Domain(host)) => host.eq_ignore_ascii_case("localhost"),
        Some(url::Host::Ipv4(ip)) => ip.is_loopback(),
        Some(url::Host::Ipv6(ip)) => ip.is_loopback(),
        None => false,
    };
    if !(url.scheme() == "https" || (url.scheme() == "http" && loopback))
        || url.host().is_none()
        || url.port() == Some(0)
        || !url.username().is_empty()
        || url.password().is_some()
        || url.fragment().is_some()
        || url.query().is_none()
    {
        return Err(OAuthError::PolicyDenied);
    }
    Ok(url)
}

pub(crate) fn open_system_browser(raw: &str) -> Result<(), OAuthError> {
    let url = checked_browser_url(raw)?;
    #[cfg(all(target_os = "macos", not(test)))]
    {
        use std::ffi::c_void;
        type Cf = *const c_void;
        #[link(name = "CoreFoundation", kind = "framework")]
        unsafe extern "C" {
            fn CFURLCreateWithBytes(
                allocator: Cf,
                bytes: *const u8,
                len: isize,
                encoding: u32,
                base: Cf,
            ) -> Cf;
            fn CFRelease(value: Cf);
        }
        #[link(name = "CoreServices", kind = "framework")]
        unsafe extern "C" {
            fn LSOpenCFURLRef(url: Cf, launched: *mut Cf) -> i32;
        }
        let bytes = url.as_str().as_bytes();
        // SAFETY: bounded UTF-8 bytes stay alive during creation, retained
        // reference is checked and released exactly once, and no output CFURL
        // is requested from LaunchServices. Stable C API in the shipped SDK.
        let status = unsafe {
            let item = CFURLCreateWithBytes(
                std::ptr::null(),
                bytes.as_ptr(),
                bytes.len() as isize,
                0x0800_0100,
                std::ptr::null(),
            );
            if item.is_null() {
                return Err(OAuthError::CallbackUnavailable);
            }
            let result = LSOpenCFURLRef(item, std::ptr::null_mut());
            CFRelease(item);
            result
        };
        if status == 0 {
            Ok(())
        } else {
            Err(OAuthError::CallbackUnavailable)
        }
    }
    #[cfg(all(windows, not(test)))]
    {
        windows_native::open_browser(&url)
    }
    #[cfg(all(target_os = "linux", not(test)))]
    {
        use std::process::{Command, Stdio};
        let mut child = Command::new("xdg-open")
            .arg(url.as_str())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| OAuthError::CallbackUnavailable)?;
        for _ in 0..20 {
            match child
                .try_wait()
                .map_err(|_| OAuthError::CallbackUnavailable)?
            {
                Some(status) => {
                    return if status.success() {
                        Ok(())
                    } else {
                        Err(OAuthError::CallbackUnavailable)
                    };
                }
                None => std::thread::sleep(Duration::from_millis(50)),
            }
        }
        // Some desktop handlers stay attached to the opened browser. Reap the
        // child off the caller without waiting for the browser window to close.
        std::thread::spawn(move || {
            let _ = child.wait();
        });
        Ok(())
    }
    #[cfg(any(not(any(target_os = "macos", target_os = "linux", windows)), test))]
    {
        let _ = url;
        Err(OAuthError::CallbackUnavailable)
    }
}

#[cfg(test)]
#[path = "mcp_auth/tests.rs"]
mod tests;
