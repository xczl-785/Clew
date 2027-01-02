use super::*;
use clew::mcp::{
    GoogleBinding,
    oauth::google::{self, Account},
};
const ID: &str = "clew_google_workspace";
const STORAGE: &str = "plugin_credential_unavailable";

#[cfg(all(test, any(windows, target_os = "macos", target_os = "linux")))]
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
            .map(|mut data| {
                let result = serde_json::from_slice(&data).map_err(|_| STORAGE);
                data.fill(0);
                result
            })
            .transpose()
    }
    fn store_google(&self, value: Option<&Account>) -> Result<(), &'static str> {
        let key = self.google_key();
        match value {
            Some(v) => {
                let mut data = serde_json::to_vec(v).map_err(|_| STORAGE)?;
                let result = if data.len() > MAX_RECORD_BYTES {
                    Err(OAuthError::Storage)
                } else {
                    self.storage.put(&key, &data)
                };
                data.fill(0);
                result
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
        let mut delay = Duration::from_millis(100);
        let flight = loop {
            let db = self.clone();
            if let Some(lock) = blocking(move || db.lock(ID, "refresh-lock-v1")).await? {
                break lock;
            }
            if tokio::time::Instant::now() >= deadline {
                return Err(OAuthError::Timeout);
            }
            tokio::time::sleep_until((tokio::time::Instant::now() + delay).min(deadline)).await;
            delay = (delay * 2).min(Duration::from_secs(1));
        };
        let db = self.clone();
        let (binding, name) = (b.clone(), name.to_owned());
        let account = blocking(move || {
            let _state = db.lock(ID, "google-grant")?.ok_or(OAuthError::Storage)?;
            if !db
                .selected_google(&binding)?
                .enabled_tools
                .iter()
                .any(|n| n == &name)
            {
                return Err(OAuthError::InsufficientScope);
            }
            let account = db
                .google_account()
                .map_err(|_| OAuthError::Storage)?
                .ok_or(OAuthError::Required)?;
            if !account.grant.as_ref().is_some_and(|g| g.binding == binding) {
                return Err(OAuthError::BindingChanged);
            }
            Ok(account)
        })
        .await?;
        let grant = account.grant.as_ref().ok_or(OAuthError::Required)?;
        if grant.fresh() && rejected != Some(&grant.access) {
            return Ok(grant.access.clone());
        }
        let mut next = grant.clone();
        let db = self.clone();
        owned_refresh(async move {
            let result = google::refresh(&account.client, &mut next).await;
            let update = match result {
                Ok(()) => Some(next),
                Err("google_grant_revoked") => None,
                Err(_) => return Err(OAuthError::DiscoveryUnavailable),
            };
            blocking(move || {
                let _flight = flight;
                db.settle_google(account, update)
            })
            .await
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

#[cfg(all(test, any(windows, target_os = "macos", target_os = "linux")))]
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
