use super::*;
use clew::mcp::{
    GoogleBinding,
    oauth::google::{self, Account},
};
const ID: &str = "clew_google_workspace";
const STORAGE: &str = "plugin_credential_unavailable";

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
        let _lock = loop {
            if let Some(lock) = self.lock(ID, "google-grant")? {
                break lock;
            }
            if tokio::time::Instant::now() >= deadline {
                return Err(OAuthError::Timeout);
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        };
        if !self
            .selected_google(b)?
            .enabled_tools
            .iter()
            .any(|n| n == name)
        {
            return Err(OAuthError::InsufficientScope);
        }
        let mut account = self
            .google_account()
            .map_err(|_| OAuthError::Storage)?
            .ok_or(OAuthError::Required)?;
        let grant = account
            .grant
            .as_mut()
            .filter(|g| g.binding == *b)
            .ok_or(OAuthError::BindingChanged)?;
        if grant.fresh() && rejected != Some(&grant.access) {
            return Ok(grant.access.clone());
        }
        match google::refresh(&account.client, grant).await {
            Ok(()) => {
                self.selected_google(b)?;
                let token = grant.access.clone();
                self.store_google(Some(&account))
                    .map_err(|_| OAuthError::Storage)?;
                Ok(token)
            }
            Err("google_grant_revoked") => {
                account.grant = None;
                self.store_google(Some(&account))
                    .map_err(|_| OAuthError::Storage)?;
                Err(OAuthError::RefreshRejected)
            }
            Err(_) => Err(OAuthError::RefreshUnconfirmed),
        }
    }
}
