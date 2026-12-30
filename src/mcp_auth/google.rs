use super::*;
use clew::mcp::{
    GoogleBinding,
    oauth::google::{self, Account},
};
const ID: &str = "clew_google_workspace";
const STORAGE: &str = "plugin_credential_unavailable";

#[cfg(all(test, any(windows, target_os = "macos")))]
#[test]
fn google_late_success_or_revocation_cannot_replace_a_new_login() {
    let f = super::tests::Fixture::new();
    let account = |id: &str| -> Account {
        serde_json::from_value(serde_json::json!({
            "client": {"clientId":"fixture", "clientSecret":"synthetic"},
            "grant": {
                "binding": GoogleBinding {id: id.into(), drive: true, ..Default::default()},
                "email":"user@example.test", "access":"access", "refresh":"refresh", "expires": 0
            }
        }))
        .unwrap()
    };
    let old = account("first");
    f.vault.commit_google(Some(&old), || Ok(())).unwrap();
    let new = account("second");
    f.vault.commit_google(Some(&new), || Ok(())).unwrap();
    for update in [None, old.grant.clone()] {
        assert_eq!(
            f.vault.settle_google(old.clone(), update),
            Err(OAuthError::BindingChanged)
        );
        assert!(f.vault.google_account().unwrap() == Some(new.clone()));
    }
}

impl McpAuthVault {
    fn google_key(&self) -> String {
        self.label("google-account-v1", ID)
    }
    pub(crate) fn google_account(&self) -> Result<Option<Account>, &'static str> {
        self.storage
            .get(&self.google_key())
            .map_err(|_| STORAGE)?
            .map(|data| serde_json::from_slice(&data).map_err(|_| STORAGE))
            .transpose()
    }
    fn store_google(&self, value: Option<&Account>) -> Result<(), &'static str> {
        let key = self.google_key();
        match value {
            Some(v) => {
                let data = serde_json::to_vec(v).map_err(|_| STORAGE)?;
                if data.len() > MAX_RECORD_BYTES {
                    return Err(STORAGE);
                }
                self.storage.put(&key, &data)
            }
            None => self.storage.clear(&key),
        }
        .map_err(|_| STORAGE)
    }
    // Called only after the uninstall CAS, with the plugin lifecycle lock
    // still held. There is no account to restore if this cleanup fails.
    pub(crate) fn purge_removed_google(&self) -> Result<(), &'static str> {
        let _lock = self
            .lock(ID, "google-grant")
            .map_err(|_| STORAGE)?
            .ok_or("busy")?;
        self.store_google(None)
    }

    pub(crate) fn commit_google<T>(
        &self,
        value: Option<&Account>,
        commit: impl FnOnce() -> Result<T, &'static str>,
    ) -> Result<T, &'static str> {
        let _lock = self
            .lock(ID, "google-grant")
            .map_err(|_| STORAGE)?
            .ok_or("busy")?;
        let old = self.google_account()?;
        self.store_google(value)?;
        match commit() {
            Ok(v) => Ok(v),
            Err(e) => {
                self.store_google(old.as_ref())?;
                Err(e)
            }
        }
    }
    pub(super) fn selected_google(&self, b: &GoogleBinding) -> Result<McpServerConfig, OAuthError> {
        let server = self.managed_server(ID, AuthKind::GoogleWorkspace)?;
        if !matches!(&server.transport,McpTransport::GoogleWorkspace(current) if current==b) {
            return Err(OAuthError::BindingChanged);
        }
        Ok(server)
    }
    pub(super) async fn google_token(
        &self,
        b: &GoogleBinding,
        name: &str,
        rejected: Option<&str>,
    ) -> Result<String, OAuthError> {
        let deadline = tokio::time::Instant::now() + Duration::from_secs(16);
        let flight = loop {
            if let Some(lock) = self.lock(ID, "refresh-lock-v1")? {
                break lock;
            }
            if tokio::time::Instant::now() >= deadline {
                return Err(OAuthError::Timeout);
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        };
        let state = self.lock(ID, "google-grant")?.ok_or(OAuthError::Storage)?;
        if !self
            .selected_google(b)?
            .enabled_tools
            .iter()
            .any(|n| n == name)
        {
            return Err(OAuthError::InsufficientScope);
        }
        let account = self
            .google_account()
            .map_err(|_| OAuthError::Storage)?
            .ok_or(OAuthError::Required)?;
        let grant = account
            .grant
            .as_ref()
            .filter(|g| g.binding == *b)
            .ok_or(OAuthError::BindingChanged)?;
        if grant.fresh() && rejected != Some(&grant.access) {
            return Ok(grant.access.clone());
        }
        let mut next = grant.clone();
        drop(state);
        let db = self.clone();
        owned_refresh(async move {
            let _flight = flight;
            let result = google::refresh(&account.client, &mut next).await;
            let update = match result {
                Ok(()) => Some(next),
                Err("google_grant_revoked") => None,
                // Google refresh tokens remain reusable on transport failure.
                Err(_) => return Err(OAuthError::DiscoveryUnavailable),
            };
            db.settle_google(account, update)
        })
        .await
    }

    fn settle_google(
        &self,
        mut original: Account,
        update: Option<google::Grant>,
    ) -> Result<String, OAuthError> {
        let _state = self.lock(ID, "google-grant")?.ok_or(OAuthError::Storage)?;
        if self
            .google_account()
            .map_err(|_| OAuthError::Storage)?
            .as_ref()
            != Some(&original)
        {
            return Err(OAuthError::BindingChanged);
        }
        original.grant = update;
        self.store_google(Some(&original))
            .map_err(|_| OAuthError::Storage)?;
        let grant = original.grant.ok_or(OAuthError::RefreshRejected)?;
        self.selected_google(&grant.binding)?;
        Ok(grant.access)
    }
}

#[cfg(all(test, any(windows, target_os = "macos")))]
#[test]
fn google_post_uninstall_cleanup_does_not_need_to_decode_the_retired_record() {
    let f = super::tests::Fixture::new();
    f.vault
        .storage
        .put(&f.vault.google_key(), b"broken")
        .unwrap();
    assert!(f.vault.google_account().is_err());
    f.vault.purge_removed_google().unwrap();
    assert!(f.vault.google_account().unwrap().is_none());
}
