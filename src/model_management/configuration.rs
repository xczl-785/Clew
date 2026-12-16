use super::*;

impl ModelManagement {
    pub(super) fn reload_file(&mut self) -> Result<(), ManagementError> {
        let snapshot = match self.store.load_unobserved() {
            Ok(snapshot) => snapshot,
            Err(error) => {
                self.file_error = Some(error.clone());
                self.snapshot = ConfigSnapshot::unreadable(error.clone());
                return Err(ManagementError::failure(
                    ManagementErrorKind::UnreadableConfiguration,
                    messages::management_unreadable_draft(),
                ));
            }
        };
        let error = snapshot.document.as_ref().err().cloned();
        if let Ok(document) = &snapshot.document {
            self.accepted = Some(document.clone());
        }
        self.snapshot = snapshot;
        self.file_error = error;
        if self.file_error.is_some() {
            return Err(ManagementError::failure(
                ManagementErrorKind::InvalidConfiguration,
                messages::management_invalid_draft(),
            ));
        }
        Ok(())
    }

    pub(super) fn lifecycle_document(&self) -> Result<ConfigFile, ManagementError> {
        if let Some(error) = &self.file_error {
            return Err(ManagementError::failure(
                ManagementErrorKind::InvalidConfiguration,
                error.clone(),
            ));
        }
        self.document().map_err(|error| {
            ManagementError::failure(ManagementErrorKind::InvalidConfiguration, error)
        })
    }

    fn cancel_service_jobs(&mut self, service: &str) {
        self.cancel_draft_probe();
        if self
            .catalog_job
            .as_ref()
            .is_some_and(|job| job.service == service)
        {
            self.catalog_job.take().unwrap().cancellation.cancel();
        }
        self.background_catalogs.retain(|job| {
            if job.service == service {
                job.cancellation.cancel();
                false
            } else {
                true
            }
        });
        self.catalog_errors.remove(service);
    }

    pub(super) fn remove_service_configuration(
        &mut self,
        service: &str,
    ) -> Result<Effect, ManagementError> {
        let mut document = self.lifecycle_document()?;
        if !document.models.services.contains_key(service) {
            return Err(ManagementError::failure(
                ManagementErrorKind::InvalidConfiguration,
                messages::management_service_removed(),
            ));
        }
        let profiles = document
            .models
            .profiles
            .iter()
            .filter(|(_, profile)| profile.service == service)
            .map(|(id, _)| id.clone())
            .collect::<Vec<_>>();
        document.models.services.remove(service);
        document
            .models
            .profiles
            .retain(|id, _| !profiles.contains(id));
        if document
            .models
            .default_profile
            .as_ref()
            .is_some_and(|id| profiles.contains(id))
        {
            document.models.default_profile = None;
        }
        let saved = self.store.save(&self.snapshot, &document)?;
        self.accept(saved);
        self.cancel_service_jobs(service);
        self.pending_memory_cleanup
            .insert(service.to_owned(), profiles);
        self.retry_memory_cleanup();
        Ok(Effect::Saved)
    }

    pub(crate) fn service_cleanup_pending(&self) -> bool {
        !self.pending_memory_cleanup.is_empty()
    }

    pub(super) fn retry_memory_cleanup(&mut self) {
        if self.pending_memory_cleanup.is_empty() {
            return;
        }
        let state_result = (|| -> Result<(), Text> {
            let bytes = self.store.load_model_state()?;
            if let Some(bytes) = &bytes {
                if let Ok(mut latest) = crate::model_memory::ModelMemory::decode(bytes) {
                    std::mem::swap(&mut latest.catalogs, &mut self.memory.catalogs);
                    self.memory = latest;
                }
            }
            for profiles in self.pending_memory_cleanup.values() {
                self.memory
                    .preferences
                    .retain(|id, _| !profiles.contains(id));
                if self
                    .memory
                    .last_selection
                    .as_ref()
                    .is_some_and(|last| profiles.contains(&last.profile))
                {
                    self.memory.last_selection = None;
                }
            }
            let updated = self.memory.encode().map_err(Text::from)?;
            self.store
                .save_model_state(&self.snapshot, bytes.as_deref(), &updated)?;
            self.memory_bytes = Some(updated);
            Ok(())
        })();
        let cache_result = (|| -> Result<(), Text> {
            let bytes = self.store.load_model_cache()?;
            if let Some(bytes) = &bytes {
                if self.memory.restore_cache(bytes).is_err() {
                    self.memory.catalogs.clear();
                }
            }
            for service in self.pending_memory_cleanup.keys() {
                self.memory.catalogs.remove(service);
            }
            let updated = self.memory.encode_cache().map_err(Text::from)?;
            self.store
                .save_model_cache(&self.snapshot, bytes.as_deref(), &updated)?;
            self.cache_bytes = Some(updated);
            Ok(())
        })();
        if state_result.is_ok() && cache_result.is_ok() {
            self.pending_memory_cleanup.clear();
        }
        self.memory_notice = if state_result.is_err() || cache_result.is_err() {
            Some(messages::management_memory_unsaved().into())
        } else {
            None
        };
    }

    pub(super) fn save_service(
        &mut self,
        edit: ServiceEdit,
        credentials: &impl CredentialStore,
    ) -> Result<String, ManagementError> {
        if edit.expected_version != self.snapshot.version() {
            return Err(ManagementError::failure(
                ManagementErrorKind::VersionConflict,
                messages::management_service_conflict(),
            ));
        }
        if edit.secret.is_some()
            && !matches!(edit.service.auth, Authentication::LocalCredential { .. })
        {
            return Err(ManagementError::failure(
                ManagementErrorKind::InvalidConfiguration,
                messages::management_key_local(),
            ));
        }
        let mut document = self.document().map_err(|_| {
            ManagementError::failure(
                ManagementErrorKind::InvalidConfiguration,
                messages::management_file_invalid(),
            )
        })?;
        let id = edit
            .id
            .clone()
            .unwrap_or_else(|| fresh_id("service", document.models.services.keys()));
        if edit.id.is_some() && !document.models.services.contains_key(&id) {
            return Err(ManagementError::failure(
                ManagementErrorKind::InvalidConfiguration,
                messages::management_service_removed(),
            ));
        }
        if let Some(old) = document.models.services.get(&id) {
            if old.backend.is_custom() && old.display_name != edit.service.display_name {
                return Err(ManagementError::failure(
                    ManagementErrorKind::InvalidConfiguration,
                    messages::management_custom_name_read_only(),
                ));
            }
            use crate::app_config::ServiceBackend::{MimoApiSdk, MimoTokenPlanSdk};
            if matches!(
                (old.backend, edit.service.backend),
                (MimoApiSdk, MimoTokenPlanSdk) | (MimoTokenPlanSdk, MimoApiSdk)
            ) && old.auth == edit.service.auth
                && edit.secret.is_none()
            {
                return Err(ManagementError::failure(
                    ManagementErrorKind::InvalidConfiguration,
                    messages::management_mimo_key(),
                ));
            }
            let affected = document
                .models
                .profiles
                .iter()
                .filter(|(_, profile)| profile.service == id)
                .map(|(id, profile)| profile.display_name.as_deref().unwrap_or(id))
                .collect::<Vec<_>>();
            if !affected.is_empty()
                && (old != &edit.service || edit.secret.is_some())
                && !edit.confirm_shared
            {
                return Err(ManagementError::SharedConfirmation {
                    affected: affected.into_iter().map(str::to_owned).collect(),
                });
            }
        }
        document
            .models
            .reset_anthropic_tool_images_for_new_endpoint(&id, &edit.service);
        document
            .models
            .services
            .insert(id.clone(), edit.service.clone());
        let saved = if let Some(secret) = edit.secret {
            self.store
                .save_with_secret(&self.snapshot, document, &id, &secret, credentials)?
        } else {
            self.store.save(&self.snapshot, &document)?
        };
        self.accept(saved);
        Ok(id)
    }

    pub(super) fn save_model(
        &mut self,
        edit: ModelEdit,
        credentials: &impl CredentialStore,
    ) -> Result<(), ManagementError> {
        if edit.expected_version != self.snapshot.version() {
            return Err(ManagementError::failure(
                ManagementErrorKind::VersionConflict,
                messages::management_form_conflict(),
            ));
        }
        if edit.secret.is_some()
            && !matches!(edit.service.auth, Authentication::LocalCredential { .. })
        {
            return Err(ManagementError::failure(
                ManagementErrorKind::InvalidConfiguration,
                messages::management_key_source(),
            ));
        }
        let mut document = self.document().map_err(|_| {
            ManagementError::failure(
                ManagementErrorKind::InvalidConfiguration,
                messages::management_file_invalid(),
            )
        })?;
        let service_id = edit
            .service_id
            .clone()
            .unwrap_or_else(|| fresh_id("service", document.models.services.keys()));
        let profile_id = edit
            .profile_id
            .clone()
            .unwrap_or_else(|| fresh_id("model", document.models.profiles.keys()));
        if edit.service_id.is_some() && !document.models.services.contains_key(&service_id) {
            return Err(ManagementError::failure(
                ManagementErrorKind::InvalidConfiguration,
                messages::management_service_removed(),
            ));
        }
        if let Some(previous) = document.models.services.get(&service_id) {
            if previous.backend.is_custom() && previous.display_name != edit.service.display_name {
                return Err(ManagementError::failure(
                    ManagementErrorKind::InvalidConfiguration,
                    messages::management_custom_name_read_only(),
                ));
            }
            use crate::app_config::ServiceBackend::{MimoApiSdk, MimoTokenPlanSdk};
            if matches!(
                (previous.backend, edit.service.backend),
                (MimoApiSdk, MimoTokenPlanSdk) | (MimoTokenPlanSdk, MimoApiSdk)
            ) && previous.auth == edit.service.auth
                && edit.secret.is_none()
            {
                return Err(ManagementError::failure(
                    ManagementErrorKind::InvalidConfiguration,
                    messages::management_mimo_key_draft(),
                ));
            }
        }
        let affected = document
            .models
            .profiles
            .iter()
            .filter(|(id, profile)| {
                profile.service == service_id && edit.profile_id.as_ref() != Some(id)
            })
            .map(|(_, profile)| profile.display_name.as_deref().unwrap_or(&profile.model))
            .collect::<Vec<_>>();
        if !affected.is_empty()
            && (document.models.services.get(&service_id) != Some(&edit.service)
                || edit.secret.is_some())
            && !edit.confirm_shared
        {
            return Err(ManagementError::SharedConfirmation {
                affected: affected.into_iter().map(str::to_owned).collect(),
            });
        }
        if edit
            .profile_id
            .as_ref()
            .is_some_and(|id| !document.models.profiles.contains_key(id))
        {
            return Err(ManagementError::failure(
                ManagementErrorKind::InvalidConfiguration,
                messages::management_model_removed_readd(),
            ));
        }
        let mut profile = edit.profile.clone();
        profile.service = service_id.clone();
        document
            .models
            .reset_anthropic_tool_images_for_new_endpoint(&service_id, &edit.service);
        document
            .models
            .services
            .insert(service_id.clone(), edit.service.clone());
        document.models.profiles.insert(profile_id, profile);
        let saved = if let Some(secret) = &edit.secret {
            self.store.save_with_secret(
                &self.snapshot,
                document,
                &service_id,
                secret,
                credentials,
            )?
        } else {
            self.store.save(&self.snapshot, &document)?
        };
        self.accept(saved);
        Ok(())
    }

    pub fn set_permission_default(
        &mut self,
        mode: clew::approvals::ApprovalMode,
    ) -> Result<(), Text> {
        let mut document = self.document()?;
        document.permissions.mode = mode;
        self.save_document(&document)
    }

    pub fn set_skill_enabled(&mut self, identity: PathBuf, enabled: bool) -> Result<(), Text> {
        let mut document = self.document()?;
        document.skills.disabled.retain(|path| path != &identity);
        if !enabled {
            document.skills.disabled.push(identity);
        }
        self.save_document(&document)
    }

    pub(super) fn document(&self) -> Result<ConfigFile, Text> {
        self.accepted
            .clone()
            .ok_or_else(|| messages::management_file_invalid().into())
    }
    pub(super) fn save_document(&mut self, document: &ConfigFile) -> Result<(), Text> {
        let saved = self
            .store
            .save(&self.snapshot, document)
            .map_err(|error| error.message())?;
        self.accept(saved);
        Ok(())
    }
    pub(super) fn accept(&mut self, snapshot: ConfigSnapshot) {
        self.accepted = snapshot.document.as_ref().ok().cloned();
        self.file_error = snapshot.document.as_ref().err().cloned();
        self.snapshot = snapshot;
    }
}
