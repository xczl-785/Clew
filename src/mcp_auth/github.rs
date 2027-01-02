//! A GitHub App login owns one protected record. The MCP row holds only a
//! fresh reference so replacing it invalidates stale connections.
use super::*;
use crate::github_device::{self, Tokens};
use ring::rand::{SecureRandom, SystemRandom};

const PREFIX: &str = "mcp-bearer-github-device-";

pub(crate) fn is_github_device(reference: &str) -> bool {
    reference.starts_with(PREFIX)
}

enum Step {
    Ready(OAuthAccess),
    Busy,
    Refresh(Tokens, AuthorizationLock),
}

#[derive(Clone)]
struct Device {
    reference: String,
    key: String,
    id: &'static str,
}

fn can_refresh(tokens: &Tokens, now: u64) -> bool {
    tokens.refresh_token.is_some() && tokens.refresh_token_expires_at.is_none_or(|t| t > now)
}

impl McpAuthVault {
    fn device(&self, id: &str, endpoint: &str, reference: &str) -> Result<Device, OAuthError> {
        let plugin = plugins::by_id("github").ok_or(OAuthError::InvalidConfiguration)?;
        if plugin.server != id || plugin.endpoint != endpoint || !is_github_device(reference) {
            return Err(OAuthError::BindingChanged);
        }
        Ok(Device {
            id: plugin.server,
            reference: reference.into(),
            key: self.label(
                "github-device-v1",
                &format!("{id}\0{endpoint}\0{reference}"),
            ),
        })
    }

    pub(crate) fn create_github_device(&self, grant: &Tokens) -> Result<String, OAuthError> {
        let client = github_device::client_id().ok_or(OAuthError::InvalidConfiguration)?;
        let plugin = plugins::by_id("github").ok_or(OAuthError::InvalidConfiguration)?;
        let mut random = [0u8; 16];
        SystemRandom::new()
            .fill(&mut random)
            .map_err(|_| OAuthError::Storage)?;
        let reference = format!("{PREFIX}{:032x}", u128::from_be_bytes(random));
        let device = self.device(plugin.server, plugin.endpoint, &reference)?;
        self.store_device(&device, client, grant)?;
        Ok(reference)
    }

    fn store_device(
        &self,
        device: &Device,
        client: &str,
        grant: &Tokens,
    ) -> Result<OAuthAccess, OAuthError> {
        let access = OAuthAccess::new(&grant.access_token, 0)?;
        let mut bytes = serde_json::to_vec(&(client, grant)).map_err(|_| OAuthError::Storage)?;
        let result = if bytes.len() <= MAX_RECORD_BYTES {
            self.storage.put(&device.key, &bytes)
        } else {
            Err(OAuthError::Storage)
        };
        bytes.fill(0);
        result?;
        Ok(access)
    }

    fn read_device(&self, device: &Device) -> Result<Option<(String, Tokens)>, OAuthError> {
        let Some(mut bytes) = self.storage.get(&device.key)? else {
            return Ok(None);
        };
        let result = serde_json::from_slice(&bytes).map_err(|_| OAuthError::Storage);
        bytes.fill(0);
        result
    }

    fn check_device(&self, device: &Device) -> Result<(), OAuthError> {
        let row = self.managed_server(device.id, AuthKind::GithubDevice)?;
        if !matches!(row.owner, McpOwner::Plugin(owner) if owner == "github")
            || !matches!(row.transport, McpTransport::BearerHttp(saved) if saved == device.reference)
        {
            return Err(OAuthError::BindingChanged);
        }
        Ok(())
    }

    pub(super) fn clear_device(
        &self,
        id: &str,
        endpoint: &str,
        reference: &str,
    ) -> Result<(), OAuthError> {
        let device = self.device(id, endpoint, reference)?;
        let _state = self.state_lock(id)?;
        self.storage.clear(&device.key)
    }

    pub(crate) fn device_rejected(
        &self,
        id: &str,
        endpoint: &str,
        reference: &str,
    ) -> Result<bool, OAuthError> {
        let device = self.device(id, endpoint, reference)?;
        let flight = self.refresh_flight(id)?;
        let Some((client, tokens)) = self.read_device(&device)? else {
            return Ok(!matches!(flight, RefreshFlight::Active));
        };
        let now = time_now();
        Ok(Some(client.as_str()) != github_device::client_id()
            || (tokens.expires_at.is_some_and(|t| t <= now) && !can_refresh(&tokens, now)))
    }

    pub(super) fn reject_device(
        &self,
        id: &str,
        endpoint: &str,
        reference: &str,
        sent: &OAuthAccess,
    ) -> Result<(), OAuthError> {
        let device = self.device(id, endpoint, reference)?;
        let _state = self.state_lock(id)?;
        self.check_device(&device)?;
        // An earlier request may receive a 401 after rotation under the same reference.
        if let Some((client, mut tokens)) = self.read_device(&device)?
            && sent.matches_token(&tokens.access_token)
        {
            if can_refresh(&tokens, time_now()) {
                tokens.expires_at = Some(0);
                self.store_device(&device, &client, &tokens)?;
            } else {
                self.storage.clear(&device.key)?;
            }
        }
        Ok(())
    }

    fn device_step(
        &self,
        device: &Device,
        client: &str,
        refresh: bool,
    ) -> Result<Step, OAuthError> {
        let Some(flight) = self.lock(device.id, "refresh-lock-v1")? else {
            return Ok(Step::Busy);
        };
        // Serialize the read and retirement against a concurrent logout or
        // confirmed 401. Only the flight lock stays held during network I/O.
        let _state = self.state_lock(device.id)?;
        self.check_device(device)?;
        let (saved, tokens) = self.read_device(device)?.ok_or(OAuthError::Required)?;
        if saved != client {
            return Err(OAuthError::BindingChanged);
        }
        let now = time_now();
        let margin = if refresh && can_refresh(&tokens, now) {
            RENEW_EARLY
        } else {
            0
        };
        if tokens
            .expires_at
            .is_none_or(|expires| expires > now + margin)
        {
            return OAuthAccess::new(&tokens.access_token, 0).map(Step::Ready);
        }
        if !refresh {
            return Err(OAuthError::Required);
        }
        if !can_refresh(&tokens, now) {
            return Err(OAuthError::RefreshRejected);
        }
        Ok(Step::Refresh(tokens, flight))
    }

    fn claim_device(&self, device: &Device, client: &str, old: &Tokens) -> Result<(), OAuthError> {
        let _state = self.state_lock(device.id)?;
        self.check_device(device)?;
        let (saved, current) = self.read_device(device)?.ok_or(OAuthError::Required)?;
        if saved != client || current != *old {
            return Err(OAuthError::BindingChanged);
        }
        // Keep the pair durable while the exclusive refresh flight is held.
        Ok(())
    }

    /// Preparation failed before the claim. Keep a still-current, usable
    /// access token available without rewriting storage or undoing revocation.
    fn unclaimed_device_failure(
        &self,
        device: &Device,
        client: &str,
        old: &Tokens,
        error: OAuthError,
    ) -> Result<Option<OAuthAccess>, OAuthError> {
        if !old.expires_at.is_some_and(|end| end > time_now()) {
            return Err(error);
        }
        let _state = self.state_lock(device.id)?;
        self.check_device(device)?;
        let (saved, current) = self.read_device(device)?.ok_or(OAuthError::Required)?;
        if saved != client || current != *old {
            return Err(OAuthError::BindingChanged);
        }
        OAuthAccess::new(&old.access_token, 0).map(Some)
    }

    fn settle_device(
        &self,
        device: &Device,
        client: &str,
        old: Tokens,
        update: Result<Tokens, OAuthError>,
    ) -> Result<Option<OAuthAccess>, OAuthError> {
        let _state = self.state_lock(device.id)?;
        self.check_device(device)?;
        let (saved, current) = self
            .read_device(device)?
            .ok_or(OAuthError::BindingChanged)?;
        if saved != client
            || current.access_token != old.access_token
            || current.refresh_token != old.refresh_token
        {
            return Err(OAuthError::BindingChanged);
        }
        match update {
            Ok(mut tokens) => {
                if tokens.refresh_token.is_none() {
                    tokens.refresh_token = old.refresh_token.clone();
                }
                if tokens.refresh_token == old.refresh_token
                    && tokens.refresh_token_expires_at.is_none()
                {
                    tokens.refresh_token_expires_at = old.refresh_token_expires_at;
                }
                self.store_device(device, client, &tokens).map(Some)
            }
            Err(e @ OAuthError::RefreshRejected) => {
                self.storage.clear(&device.key)?;
                Err(e)
            }
            Err(e) => {
                let access = OAuthAccess::new(&current.access_token, 0)?;
                if e != OAuthError::RefreshUnconfirmed
                    && current.expires_at.is_some_and(|end| end > time_now())
                {
                    Ok(Some(access))
                } else {
                    Err(e)
                }
            }
        }
    }

    /// Use only the current, exact built-in GitHub device grant. Package intake
    /// sends it only to the fixed GitHub REST authority, never to a package URL.
    pub(crate) async fn github_package_access(&self, refresh: bool) -> Option<OAuthAccess> {
        let plugin = plugins::by_id("github")?;
        let db = self.clone();
        let row = blocking(move || db.managed_server(plugin.server, AuthKind::GithubDevice))
            .await
            .ok()?;
        let McpTransport::BearerHttp(reference) = row.transport else {
            return None;
        };
        if !is_github_device(&reference) {
            return None;
        }
        if refresh {
            return self
                .device_access(plugin.server, plugin.endpoint, &reference, true)
                .await
                .ok()
                .flatten();
        }
        let client = github_device::client_id()?;
        let device = self
            .device(plugin.server, plugin.endpoint, &reference)
            .ok()?;
        let db = self.clone();
        blocking(move || db.observe_device_access(&device, client))
            .await
            .ok()
            .flatten()
    }

    fn observe_device_access(
        &self,
        device: &Device,
        client: &str,
    ) -> Result<Option<OAuthAccess>, OAuthError> {
        let RefreshFlight::Idle { _guard } = self.refresh_flight(device.id)? else {
            return Ok(None);
        };
        let state = self.open_lock_file(device.id, "state-lock-v1", false)?;
        if let Some(lock) = &state
            && lock.file.try_lock_shared().is_err()
        {
            return Ok(None);
        }
        self.check_device(device)?;
        if self.fence(device.id)?.pending.is_some() {
            return Ok(None);
        }
        let Some((saved, tokens)) = self.read_device(device)? else {
            return Ok(None);
        };
        if saved != client || tokens.expires_at.is_some_and(|at| at <= time_now()) {
            return Ok(None);
        }
        OAuthAccess::new(&tokens.access_token, 0).map(Some)
    }

    pub(super) async fn device_access(
        &self,
        id: &str,
        endpoint: &str,
        reference: &str,
        refresh: bool,
    ) -> Result<Option<OAuthAccess>, OAuthError> {
        let client = github_device::client_id().ok_or(OAuthError::InvalidConfiguration)?;
        let device = self.device(id, endpoint, reference)?;
        let deadline = tokio::time::Instant::now() + REFRESH_WAIT;
        let mut delay = Duration::from_millis(100);
        loop {
            let (db, key) = (self.clone(), device.clone());
            match blocking(move || db.device_step(&key, client, refresh)).await? {
                Step::Ready(access) => return Ok(Some(access)),
                Step::Busy => tokio::select! {
                    _ = tokio::time::sleep_until(deadline) => return Err(OAuthError::Timeout),
                    _ = tokio::time::sleep(delay) => { delay = (delay * 2).min(Duration::from_secs(1)); }
                },
                Step::Refresh(old, flight) => {
                    let db = self.clone();
                    return owned_refresh(async move {
                        // Route setup may wait on PAC; do not retire an old
                        // rotating token before that pre-dispatch step succeeds.
                        let prepared = match github_device::prepare_refresh().await {
                            Ok(prepared) => prepared,
                            Err(error) => {
                                return blocking(move || {
                                    let _flight = flight;
                                    db.unclaimed_device_failure(&device, client, &old, error)
                                })
                                .await;
                            }
                        };
                        let vault = db.clone();
                        let key = device.clone();
                        let old = blocking(move || {
                            vault.claim_device(&key, client, &old)?;
                            Ok(old)
                        })
                        .await?;
                        let token = old.refresh_token.as_deref().ok_or(OAuthError::Required)?;
                        let update = prepared.send(client, token).await;
                        blocking(move || {
                            let _flight = flight;
                            db.settle_device(&device, client, old, update)
                        })
                        .await
                    })
                    .await;
                }
            }
        }
    }
}

#[cfg(all(test, any(windows, target_os = "macos", target_os = "linux")))]
mod tests {
    use super::*;

    fn fixture_tokens(access: &str, expires: u64) -> Tokens {
        Tokens {
            access_token: access.into(),
            expires_at: Some(expires),
            refresh_token: Some("synthetic-refresh".into()),
            refresh_token_expires_at: Some(time_now() + 2000),
        }
    }

    #[test]
    fn passive_package_check_uses_current_grant_without_creating_locks_or_rotating() {
        let f = super::super::tests::Fixture::new();
        let db = &f.vault;
        let reference = "mcp-bearer-github-device-fixture";
        let id = "clew_github";
        let (row, _) = super::super::tests::managed_fixture_server(
            &f,
            id,
            McpTransport::BearerHttp(reference.into()),
        );
        let device = db.device(id, &row.url, reference).unwrap();
        assert!(
            db.observe_device_access(&device, "client")
                .unwrap()
                .is_none()
        );
        db.store_device(
            &device,
            "client",
            &fixture_tokens("synthetic-expired", time_now()),
        )
        .unwrap();
        assert!(
            db.observe_device_access(&device, "client")
                .unwrap()
                .is_none()
        );
        assert_eq!(
            db.read_device(&device).unwrap().unwrap().1.access_token,
            "synthetic-expired"
        );
        db.store_device(
            &device,
            "client",
            &fixture_tokens("synthetic-valid", time_now() + 100),
        )
        .unwrap();
        assert!(
            db.observe_device_access(&device, "client")
                .unwrap()
                .unwrap()
                .matches_token("synthetic-valid")
        );
        assert!(
            db.observe_device_access(&device, "different-client")
                .unwrap()
                .is_none()
        );
        assert!(
            db.open_lock_file(id, "refresh-lock-v1", false)
                .unwrap()
                .is_none()
        );
        assert!(
            db.open_lock_file(id, "state-lock-v1", false)
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn rotation_retires_old_pair_and_late_rejections_do_not_clear_new_tokens() {
        let f = super::super::tests::Fixture::new();
        let db = &f.vault;
        let reference = "mcp-bearer-github-device-fixture";
        let id = "clew_github";
        let (row, _) = super::super::tests::managed_fixture_server(
            &f,
            id,
            McpTransport::BearerHttp(reference.into()),
        );
        let key = db.device(id, &row.url, reference).unwrap();
        let old = db
            .store_device(&key, "client", &fixture_tokens("synthetic-old", time_now()))
            .unwrap();
        assert!(matches!(
            db.device_step(&key, "other", true),
            Err(OAuthError::BindingChanged)
        ));
        assert!(matches!(
            db.device_step(&key, "client", false),
            Err(OAuthError::Required)
        ));
        let Step::Refresh(token, flight) = db.device_step(&key, "client", true).unwrap() else {
            panic!("expected rotation");
        };
        assert_eq!(token.refresh_token.as_deref(), Some("synthetic-refresh"));
        db.claim_device(&key, "client", &token).unwrap();
        assert!(db.read_device(&key).unwrap().is_some());
        assert!(matches!(
            db.device_step(&key, "client", true),
            Ok(Step::Busy)
        ));
        let new = db
            .settle_device(
                &key,
                "client",
                token,
                Ok(fixture_tokens("synthetic-new", time_now() + 200)),
            )
            .unwrap()
            .unwrap();
        drop(flight);
        db.reject_device(id, &row.url, reference, &old).unwrap();
        let Step::Ready(current) = db.device_step(&key, "client", true).unwrap() else {
            panic!("expected fresh access");
        };
        assert!(current.matches_token("synthetic-new"));
        db.reject_device(id, &row.url, reference, &new).unwrap();
        let Step::Refresh(next, _flight) = db.device_step(&key, "client", true).unwrap() else {
            panic!("401 must retain the valid refresh token");
        };
        assert_eq!(next.refresh_token.as_deref(), Some("synthetic-refresh"));
        assert_eq!(next.expires_at, Some(0));
    }

    #[test]
    fn device_preflight_failure_preserves_old_grant_without_reviving_logout() {
        let f = super::super::tests::Fixture::new();
        let db = &f.vault;
        let id = "clew_github";
        let reference = "mcp-bearer-github-device-preflight";
        let (row, _) = super::super::tests::managed_fixture_server(
            &f,
            id,
            McpTransport::BearerHttp(reference.into()),
        );
        let key = db.device(id, &row.url, reference).unwrap();
        let client = github_device::client_id().unwrap_or("client");
        // Both an expired and a near-expiry grant remain byte-for-byte
        // unchanged on a preclaim route timeout. The valid access fallback
        // retains the same semantics as the prior early renewal path.
        for expires in [0, time_now() + RENEW_EARLY - 1] {
            let prior = fixture_tokens("old", expires);
            db.store_device(&key, client, &prior).unwrap();
            let before = db.storage.get(&key.key).unwrap();
            let Step::Refresh(old, _flight) = db.device_step(&key, client, true).unwrap() else {
                panic!("expected early refresh or expired grant");
            };
            assert!(matches!(db.device_step(&key, client, true), Ok(Step::Busy)));
            let result = db.unclaimed_device_failure(&key, client, &old, OAuthError::Timeout);
            if expires == 0 {
                assert_eq!(result.err(), Some(OAuthError::Timeout));
            } else {
                assert!(result.unwrap().unwrap().matches_token("old"));
            }
            assert_eq!(db.storage.get(&key.key).unwrap(), before);
        }
        let Step::Refresh(old, _flight) = db.device_step(&key, client, true).unwrap() else {
            panic!();
        };
        db.clear_device(id, &row.url, reference).unwrap();
        assert_eq!(
            db.unclaimed_device_failure(&key, client, &old, OAuthError::Timeout)
                .err(),
            Some(OAuthError::Required)
        );
        assert!(db.read_device(&key).unwrap().is_none());
    }

    #[test]
    fn device_renewal_preserves_uncertain_grants_but_not_rejection_or_logout() {
        let f = super::super::tests::Fixture::new();
        let db = &f.vault;
        let id = "clew_github";
        let reference = "mcp-bearer-github-device-rotation";
        let (row, _) = super::super::tests::managed_fixture_server(
            &f,
            id,
            McpTransport::BearerHttp(reference.into()),
        );
        let key = db.device(id, &row.url, reference).unwrap();
        let client = github_device::client_id().unwrap_or("client");
        for error in [
            OAuthError::DiscoveryUnavailable,
            OAuthError::Timeout,
            OAuthError::NetworkProxy,
            OAuthError::RefreshRejected,
            OAuthError::RefreshUnconfirmed,
        ] {
            let expires = if error == OAuthError::RefreshUnconfirmed {
                time_now() + 5
            } else {
                0
            };
            db.store_device(&key, client, &fixture_tokens("old", expires))
                .unwrap();
            let Step::Refresh(old, _guard) = db.device_step(&key, client, true).unwrap() else {
                panic!()
            };
            db.claim_device(&key, client, &old).unwrap();
            assert_eq!(
                db.settle_device(&key, client, old, Err(error)).err(),
                Some(error)
            );
            assert!(matches!(db.device_step(&key, client, true), Ok(Step::Busy)));
            drop(_guard);
            if error == OAuthError::RefreshRejected {
                assert!(db.read_device(&key).unwrap().is_none());
            } else {
                let Step::Refresh(retry, _) = db.device_step(&key, client, true).unwrap() else {
                    panic!("expected an on-demand retry");
                };
                assert_eq!(retry.refresh_token.as_deref(), Some("synthetic-refresh"));
            }
        }
        db.store_device(&key, client, &fixture_tokens("old", 0))
            .unwrap();
        let Step::Refresh(old, _guard) = db.device_step(&key, client, true).unwrap() else {
            panic!()
        };
        db.claim_device(&key, client, &old).unwrap();
        db.clear_device(id, &row.url, reference).unwrap();
        assert_eq!(
            db.settle_device(
                &key,
                client,
                old,
                Ok(fixture_tokens("new", time_now() + 600))
            )
            .err(),
            Some(OAuthError::BindingChanged)
        );
        assert!(db.read_device(&key).unwrap().is_none());
    }

    #[test]
    fn device_records_require_exact_endpoint_and_active_reference() {
        let f = super::super::tests::Fixture::new();
        let db = &f.vault;
        let reference = "mcp-bearer-github-device-fixture";
        let id = "clew_github";
        let (row, _) = super::super::tests::managed_fixture_server(
            &f,
            id,
            McpTransport::BearerHttp(reference.into()),
        );
        let key = db.device(id, &row.url, reference).unwrap();
        db.store_device(
            &key,
            "client",
            &fixture_tokens("synthetic-new", time_now() + 200),
        )
        .unwrap();
        assert_eq!(
            db.clear_bearer(id, "https://other.example.test", reference),
            Err(OAuthError::BindingChanged)
        );
        assert!(db.read_device(&key).unwrap().is_some());
        super::super::tests::managed_fixture_server(
            &f,
            id,
            McpTransport::BearerHttp("mcp-bearer-github-device-replacement".into()),
        );
        assert!(matches!(
            db.device_step(&key, "client", true),
            Err(OAuthError::BindingChanged)
        ));
        db.clear_bearer(id, &row.url, reference).unwrap();
        assert!(db.read_device(&key).unwrap().is_none());
    }
}
