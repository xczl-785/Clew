use super::*;

/// A draft key is resolved entirely in memory; tests cannot create stored credentials.
pub(super) struct DraftCredentials<'a, C> {
    pub(super) credentials: &'a C,
    pub(super) secret: Option<&'a str>,
}
impl<C: CredentialStore> CredentialStore for DraftCredentials<'_, C> {
    fn read(&self, reference: &str) -> Result<Option<String>, String> {
        if reference == "draft-probe" && self.secret.is_some() {
            Ok(self.secret.map(str::to_owned))
        } else {
            self.credentials.read(reference)
        }
    }
    fn create(&self, _: &str) -> Result<String, String> {
        Err("草稿测试禁止写入凭据".to_owned())
    }
    fn delete(&self, _: &str) -> Result<(), String> {
        Err("草稿测试禁止删除凭据".to_owned())
    }
}

impl ModelManagement {
    pub(super) fn bound_account_view(&self) -> crate::siwc_management::AccountView {
        let mut view = self.accounts.view();
        view.connections.retain(|connection| {
            self.bound_account_services(&connection.registration_id)
                .next()
                .is_some()
        });
        view
    }

    fn bound_account_services<'a>(
        &'a self,
        registration: &'a str,
    ) -> impl Iterator<Item = &'a str> {
        self.accepted
            .iter()
            .flat_map(|document| &document.models.services)
            .filter_map(move |(id, service)| match &service.auth {
                Authentication::SiwcAccount {
                    registration: bound,
                } if bound == registration => Some(id.as_str()),
                _ => None,
            })
    }

    pub(super) fn execute_siwc(
        &mut self,
        command: crate::siwc_management::AccountCommand,
        credentials: &impl CredentialStore,
    ) -> Result<Effect, ManagementError> {
        use crate::siwc_management::AccountCommand;
        let failure = |message: Text| {
            ManagementError::failure(ManagementErrorKind::CredentialPreparation, message)
        };
        match command {
            AccountCommand::Refresh => self.accounts.refresh(),
            AccountCommand::Cancel => {
                self.accounts.cancel();
                self.account_version = None;
            }
            AccountCommand::AcknowledgeUsage => {
                self.store.ensure_writable()?;
                self.accounts.acknowledge_usage().map_err(failure)?
            }
            AccountCommand::Login(registration) => {
                self.store.ensure_writable()?;
                if registration.as_deref().is_some_and(|registration| {
                    self.bound_account_services(registration).next().is_none()
                }) {
                    return Err(failure(messages::management_service_removed().into()));
                }
                self.account_version = Some(self.snapshot.version());
                self.accounts.login(registration).map_err(failure)?;
            }
            AccountCommand::Disconnect(registration) => {
                let mut targets = self.bound_account_services(&registration);
                let service = targets
                    .next()
                    .map(str::to_owned)
                    .ok_or_else(|| failure(messages::management_service_removed().into()))?;
                if targets.next().is_some() {
                    return Err(failure(
                        messages::management_account_choose_connection().into(),
                    ));
                }
                drop(targets);
                self.remove_service_configuration(&service)?;
                self.accounts.message(messages::accounts_disconnected());
                return Ok(Effect::Saved);
            }
            AccountCommand::Select(registration) => {
                if self.bound_account_services(&registration).next().is_none()
                    || self.accounts.status(&registration).is_none()
                {
                    return Err(failure(messages::management_account_unverified().into()));
                }
                let service = self.bind_siwc_registration(&registration, credentials)?;
                return Ok(Effect::SiwcBound(service));
            }
            AccountCommand::ManageUsage => {
                crate::siwc_management::open_url(clew::siwc_auth::MANAGE_USAGE_URL)
                    .map_err(failure)?
            }
            AccountCommand::OpenLoginUrl => {
                let view = self.accounts.view();
                let url = view
                    .authorization_url
                    .as_deref()
                    .ok_or_else(|| failure(messages::management_no_auth_link().into()))?;
                crate::siwc_management::open_url(url).map_err(failure)?;
            }
        }
        Ok(Effect::Opened)
    }

    fn bind_siwc_registration(
        &mut self,
        registration: &str,
        credentials: &impl CredentialStore,
    ) -> Result<String, ManagementError> {
        self.store.ensure_writable()?;
        let mut document = self.document().map_err(|message| {
            ManagementError::failure(ManagementErrorKind::InvalidConfiguration, message)
        })?;
        let auth = Authentication::SiwcAccount {
            registration: registration.to_owned(),
        };
        if let Some(id) = document
            .models
            .services
            .iter()
            .find(|(_, service)| {
                service.backend == crate::app_config::ServiceBackend::ChatgptSiwc
                    && service.auth == auth
            })
            .map(|(id, _)| id.clone())
        {
            if matches!(
                self.accounts.status(registration),
                Some(clew::siwc_auth::ConnectionStatus::Ready)
            ) {
                let _ = self.start_background_catalog(&id, credentials);
            }
            return Ok(id);
        }
        let id = fresh_id("chatgpt", document.models.services.keys());
        let label = format!(
            "ChatGPT · {}",
            registration.chars().take(8).collect::<String>()
        );
        document.models.services.insert(
            id.clone(),
            ServiceSettings {
                additional_tools: false,
                display_name: Some(label),
                visible: true,
                backend: crate::app_config::ServiceBackend::ChatgptSiwc,
                base_url: String::new(),
                auth,
                extra_body: serde_json::json!({}),
                reasoning: None,
                vertex: None,
            },
        );
        self.save_document(&document).map_err(|message| {
            ManagementError::failure(ManagementErrorKind::ConfigurationWrite, message)
        })?;
        // Account authentication commit and config binding have separate owners.
        // Directory discovery does not publish a working model or change defaults.
        if matches!(
            self.accounts.status(registration),
            Some(clew::siwc_auth::ConnectionStatus::Ready)
        ) && let Err(error) = self.start_background_catalog(&id, credentials)
        {
            self.catalog_errors.insert(id.clone(), error.into());
        }
        Ok(id)
    }

    /// Explicit desktop account flight only. Never used by ordinary model reads.
    pub(crate) fn desktop_account_poll(&mut self) -> (crate::siwc_management::AccountView, bool) {
        let _ = self.reload_file();
        self.collect_accounts();
        self.collect_catalog();
        let pending = self.accounts.busy()
            || !self.background_catalogs.is_empty()
            || self.catalog_job.is_some();
        (self.accounts.view(), pending)
    }

    pub(super) fn collect_accounts(&mut self) -> bool {
        if self.accounts.busy() && self.account_version.as_ref() != Some(&self.snapshot.version()) {
            self.accounts.cancel();
            self.accounts
                .message(messages::management_account_version_cancel());
            self.account_version = None;
        }
        let (changed, completion) = self.accounts.poll();
        if let Some(result) = completion {
            let version = self.account_version.take();
            if let Ok(crate::siwc_management::Completion::LoggedIn {
                registration,
                status,
                ..
            }) = result
            {
                if version.as_ref() != Some(&self.snapshot.version()) {
                    self.accounts
                        .message(messages::management_account_version_unbound());
                } else {
                    if let Err(error) =
                        self.bind_siwc_registration(&registration, &SystemCredentials)
                    {
                        self.accounts.message(error.message());
                    }
                    if status != clew::siwc_auth::ConnectionStatus::Ready {
                        self.accounts.message(messages::management_account_plan());
                    }
                }
            }
        }
        changed
    }

    pub(super) fn validate_provider_target(
        &self,
        edit: &ProviderEdit,
    ) -> Result<(), ManagementError> {
        if let Some(id) = &edit.service.id {
            let document = self.document().map_err(|_| {
                ManagementError::failure(
                    ManagementErrorKind::InvalidConfiguration,
                    messages::management_file_invalid(),
                )
            })?;
            if let Some(old) = document.models.services.get(id) {
                let proposed = &edit.service.service;
                if (old.backend.is_google() || proposed.backend.is_google())
                    && old.backend != proposed.backend
                {
                    return Err(ManagementError::failure(
                        ManagementErrorKind::InvalidConfiguration,
                        "A Google native service cannot be changed to another provider; create a separate service",
                    ));
                }
                if old.changes_vertex_auth_method(proposed) {
                    return Err(ManagementError::failure(
                        ManagementErrorKind::InvalidConfiguration,
                        "Use a separate Vertex service to change authentication method",
                    ));
                }
            }
        }
        if let Some((Some(profile_id), _)) = &edit.model {
            let document = self.document().map_err(|_| {
                ManagementError::failure(
                    ManagementErrorKind::InvalidConfiguration,
                    messages::management_file_invalid(),
                )
            })?;
            let old = document.models.profiles.get(profile_id).ok_or_else(|| {
                ManagementError::failure(
                    ManagementErrorKind::InvalidConfiguration,
                    messages::management_model_removed(),
                )
            })?;
            if edit.service.id.as_deref() != Some(old.service.as_str()) {
                return Err(ManagementError::failure(
                    ManagementErrorKind::InvalidConfiguration,
                    messages::management_model_scope(),
                ));
            }
        }
        if edit.service.secret.is_some()
            && !matches!(
                edit.service.service.auth,
                Authentication::LocalCredential { .. }
            )
        {
            return Err(ManagementError::failure(
                ManagementErrorKind::InvalidConfiguration,
                messages::management_key_local(),
            ));
        }
        if edit.model.is_some() != edit.service.service.backend.is_custom() {
            return Err(ManagementError::failure(
                ManagementErrorKind::InvalidConfiguration,
                messages::management_custom_model(),
            ));
        }
        Ok(())
    }
    pub(super) fn provider_draft_document(
        &self,
        edit: &ProviderEdit,
    ) -> Result<(ConfigFile, String), ManagementError> {
        let mut document = self.document().map_err(|_| {
            ManagementError::failure(
                ManagementErrorKind::InvalidConfiguration,
                messages::management_file_invalid(),
            )
        })?;
        let (profile_id, mut profile) = edit.model.clone().ok_or_else(|| {
            ManagementError::failure(
                ManagementErrorKind::InvalidConfiguration,
                messages::management_sdk_probe(),
            )
        })?;
        let service_id = edit
            .service
            .id
            .clone()
            .unwrap_or_else(|| fresh_id("service", document.models.services.keys()));
        let profile_id =
            profile_id.unwrap_or_else(|| fresh_id("model", document.models.profiles.keys()));
        profile.service = service_id.clone();
        document
            .models
            .services
            .insert(service_id, edit.service.service.clone());
        document.models.profiles.insert(profile_id.clone(), profile);
        Ok((document, profile_id))
    }
    pub(super) fn cancel_draft_probe(&mut self) {
        if let Some(job) = self.draft_probe_job.take() {
            let _span = job.span.clone().entered();
            tracing::info!(event = "probe_cancel_requested");
            job.cancellation.cancel();
        }
        self.draft_probe = None;
    }
    pub(super) fn collect_draft_probe(&mut self) -> bool {
        self.collect_draft_probe_with_credentials(&SystemCredentials)
    }
    pub(super) fn collect_draft_probe_with_credentials(
        &mut self,
        credentials: &impl CredentialStore,
    ) -> bool {
        let Some(job) = self.draft_probe_job.as_mut() else {
            return false;
        };
        let result = match job.receiver.try_recv() {
            Ok(result) => result,
            Err(tokio::sync::oneshot::error::TryRecvError::Empty) => return false,
            Err(_) => Err(clew::i18n::messages::diagnostics_probe_no_result().into()),
        };
        let job = self.draft_probe_job.take().unwrap();
        let _span = job.span.clone().entered();
        let result = if job.cancellation.is_cancelled() {
            tracing::info!(event = "probe_result_discarded", reason = "cancelled");
            Err(clew::i18n::messages::diagnostics_probe_discard_cancelled().into())
        } else if job.version != self.snapshot.version()
            || (!job.draft_secret
                && job
                    .auth_service
                    .resolve_auth_text(credentials)
                    .ok()
                    .as_ref()
                    != Some(&job.auth))
        {
            tracing::info!(event = "probe_result_discarded", reason = "scope_changed");
            Err(clew::i18n::messages::diagnostics_probe_stale().into())
        } else {
            result
        };
        self.draft_probe = Some(DraftProbeView {
            revision: job.revision,
            running: false,
            result: Some(result.unwrap_or_else(|error| error)),
        });
        true
    }
}
