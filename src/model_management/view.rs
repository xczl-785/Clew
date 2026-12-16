use super::*;

impl ModelManagement {
    pub fn config(&self) -> Result<AppConfig, Text> {
        AppConfig::from_document_text(
            self.accepted
                .as_ref()
                .ok_or_else(messages::management_config_not_ready)?,
        )
        .map_err(Into::into)
    }

    pub fn accounts_root(&self) -> std::path::PathBuf {
        crate::siwc_management::accounts_root(self.store.path())
    }

    pub fn selection(&self, explicit: Option<&str>) -> Result<Option<ResolvedModel>, Text> {
        if let Some(name) = explicit {
            return self.resolve_working(name).map(Some);
        }
        let Some(document) = &self.accepted else {
            return Ok(None);
        };
        if let Some(name) = document.models.default_profile.as_deref() {
            return self.resolve_working(name).map(Some);
        }
        let Some(last) = &self.memory.last_selection else {
            return Ok(None);
        };
        let Ok(model) = self.resolve(&last.profile) else {
            return Ok(None);
        };
        let Ok(auth) = preference_auth(&model, &SystemCredentials) else {
            return Ok(None);
        };
        if last.scope
            != self
                .memory
                .preference_scope(self.store.path(), &model, &auth, &model.reasoning)
        {
            return Ok(None);
        }
        self.resolve_working(&last.profile).map(Some)
    }

    pub fn resolve(&self, id: &str) -> Result<ResolvedModel, Text> {
        let model = self.configured_model(id)?;
        self.guard_account_access(&model)?;
        Ok(model)
    }

    // Metadata presentation is read-only; credential preparation is gated separately.
    fn configured_model(&self, id: &str) -> Result<ResolvedModel, Text> {
        self.config()?
            .resolve_model_text(Some(id))
            .map_err(Text::from)
            .map(|model| model.with_config_source(self.store.path()))
            .map(|model| apply_debug_model(model, self.debug_compact))
    }

    pub(super) fn guard_account_access(&self, model: &ResolvedModel) -> Result<(), Text> {
        if model.backend() == crate::app_config::ServiceBackend::ChatgptSiwc {
            self.store
                .ensure_writable()
                .map_err(|error| error.message())?;
        }
        Ok(())
    }

    pub fn set_debug_compact(&mut self, enabled: bool) {
        self.debug_compact = enabled;
    }

    #[cfg(test)]
    pub fn set_current(&mut self, id: Option<String>) {
        self.current_id = id;
    }

    pub fn publish_current(
        &mut self,
        model: Option<&ResolvedModel>,
        ready: bool,
        session_error: Option<&Text>,
    ) {
        self.current_id = model.map(|model| model.profile_name.clone());
        self.current_model = model.cloned();
        self.current_ready = ready;
        self.session_error = session_error.cloned();
    }

    pub fn can_submit(&self) -> Result<(), Text> {
        if let Some(error) = &self.file_error {
            return Err(error.clone());
        }
        let id = self
            .current_id
            .as_deref()
            .ok_or_else(messages::management_no_model)?;
        if !self
            .accepted
            .as_ref()
            .is_some_and(|document| document.models.profiles.contains_key(id))
        {
            return Err(messages::management_current_removed().into());
        }
        let document = self.accepted.as_ref().unwrap();
        let profile = &document.models.profiles[id];
        let service = &document.models.services[&profile.service];
        if (service.backend.provider().is_some()
            || service.backend == crate::app_config::ServiceBackend::GeminiDeveloper)
            && matches!(service.auth, Authentication::None)
        {
            return Err(messages::config_sdk_key(&profile.service).into());
        }
        Ok(())
    }

    /// Translate an opaque desktop revision into the same candidate the TUI
    /// dispatches. A model-only pick keeps that profile's scoped working effort.
    pub(crate) fn desktop_model_choice(
        &mut self,
        profile: String,
        revision: &str,
        reasoning: Option<clew::ReasoningPolicy>,
    ) -> Result<ModelChoice, &'static str> {
        self.poll();
        self.reload_committed_catalogs();
        if self.snapshot.desktop_revision() != revision {
            return Err("version_conflict");
        }
        if !self
            .accepted
            .as_ref()
            .and_then(|doc| doc.models.profiles.get(&profile).map(|p| (doc, p)))
            .is_some_and(|(doc, p)| p.visible && doc.models.services[&p.service].visible)
        {
            return Err("invalid_profile");
        }
        let working = self
            .resolve_working(&profile)
            .map_err(|_| "model_unavailable")?;
        Ok(ModelChoice {
            profile,
            version: self.snapshot.version(),
            reasoning: reasoning.unwrap_or(working.reasoning),
            new_thread: false,
        })
    }

    pub(crate) fn model_memory_unsaved(&self) -> bool {
        self.memory_notice.is_some()
    }

    pub fn resolve_choice(&mut self, choice: &ModelChoice) -> Result<ResolvedModel, Text> {
        self.poll();
        self.reload_committed_catalogs();
        if self.snapshot.version() != choice.version {
            return Err(messages::management_choice_stale().into());
        }
        let document = self.document()?;
        let profile = document
            .models
            .profiles
            .get(&choice.profile)
            .ok_or_else(messages::management_choice_removed)?;
        let metadata = self.metadata(&choice.profile, &SystemCredentials);
        let service = &document.models.services[&profile.service];
        if let Some(error) = metadata.refusal_for(profile.effective_protocol_label(service)) {
            return Err(error.into());
        }
        // A working effort is not the file baseline. If these are conflated,
        // TurnModelSource sees a spurious file edit and discards the choice.
        AppConfig::from_document_text(&document)?
            .resolve_model_with_reasoning_text(&choice.profile, &choice.reasoning)
            .map_err(Text::from)
            .and_then(|model| {
                self.guard_account_access(&model).map_err(|error| error)?;
                Ok(model)
            })
            .map(|model| model.with_config_source(self.store.path()))
            .map(|model| apply_debug_model(model, self.debug_compact))
    }
    pub(super) fn remembered_policy(
        &self,
        id: &str,
        credentials: &impl CredentialStore,
    ) -> Option<clew::ReasoningPolicy> {
        let stored = self.memory.preferences.get(id)?;
        let model = self.resolve(id).ok()?;
        let auth = preference_auth(&model, credentials).ok()?;
        if stored.scope
            != self
                .memory
                .preference_scope(self.store.path(), &model, &auth, &model.reasoning)
        {
            return None;
        }
        let mut document = self.accepted.clone()?;
        document.models.profiles.get_mut(id)?.reasoning = stored.policy.clone();
        AppConfig::from_document_text(&document).ok()?;
        if let Some(effort) = stored.policy.effort() {
            let capability = self.capability(id, credentials);
            if !capability.levels.is_empty()
                && !capability.levels.iter().any(|level| level == effort)
            {
                return None;
            }
        }
        Some(stored.policy.clone())
    }
    pub(super) fn resolve_working(&self, id: &str) -> Result<ResolvedModel, Text> {
        let mut model = self.resolve(id)?;
        if let Some(policy) = self.remembered_policy(id, &SystemCredentials) {
            model.reasoning = policy;
        }
        model.reasoning = self.working_policy(id, model.reasoning, &SystemCredentials);
        Ok(model)
    }
    fn working_policy(
        &self,
        id: &str,
        policy: clew::ReasoningPolicy,
        credentials: &impl CredentialStore,
    ) -> clew::ReasoningPolicy {
        let Some(document) = &self.accepted else {
            return policy;
        };
        let Some(profile) = document.models.profiles.get(id) else {
            return policy;
        };
        Self::working_policy_for(
            &document.models.services[&profile.service],
            policy,
            &self.capability(id, credentials),
        )
    }
    fn working_policy_for(
        service: &ServiceSettings,
        policy: clew::ReasoningPolicy,
        capability: &CapabilityView,
    ) -> clew::ReasoningPolicy {
        if service.backend == crate::app_config::ServiceBackend::OpenaiSdk
            && policy == clew::ReasoningPolicy::Off
        {
            if !capability.levels.is_empty()
                && !capability.levels.iter().any(|level| level == "none")
            {
                // Old API profiles were generated as Off even for models that cannot disable reasoning.
                // Repair only the working selection; retain the saved profile and its preference scope.
                return clew::ReasoningPolicy::ServiceDefault;
            }
        }
        policy
    }
    pub fn remember_selection(&mut self, snapshot: &ModelSnapshot) {
        let Some(configured_policy) = self
            .accepted
            .as_ref()
            .and_then(|document| document.models.profiles.get(&snapshot.model.profile_name))
            .map(|profile| &profile.reasoning)
        else {
            return;
        };
        let scope = self.memory.preference_scope(
            self.store.path(),
            &snapshot.model,
            snapshot.config.preference_auth(),
            configured_policy,
        );
        self.memory.last_selection = Some(crate::model_memory::LastSelection {
            profile: snapshot.model.profile_name.clone(),
            scope: scope.clone(),
        });
        self.memory.preferences.insert(
            snapshot.model.profile_name.clone(),
            crate::model_memory::Preference {
                scope,
                policy: snapshot.model.reasoning.clone(),
            },
        );
        self.persist_memory();
    }

    pub fn view(&self) -> View {
        self.view_with_credentials(&SystemCredentials)
    }

    fn service_unavailable(
        &self,
        service: &ServiceSettings,
        credentials: &impl CredentialStore,
    ) -> Option<Text> {
        match &service.auth {
            Authentication::SiwcAccount { registration } => {
                match self.accounts.status(registration) {
                    Some(clew::siwc_auth::ConnectionStatus::Ready) => None,
                    Some(status) => Some(
                        messages::management_account_status(
                            crate::siwc_management::status_messages(status).1,
                        )
                        .into(),
                    ),
                    None => Some(messages::management_account_checking().into()),
                }
            }
            Authentication::None
                if service.backend.provider().is_some()
                    || service.backend == crate::app_config::ServiceBackend::GeminiDeveloper =>
            {
                Some(messages::config_sdk_key(service.backend.label()).into())
            }
            Authentication::None | Authentication::GoogleAdc => None,
            Authentication::BearerEnv { variable } => std::env::var(variable)
                .ok()
                .filter(|key| !key.trim().is_empty())
                .is_none()
                .then(|| messages::management_environment_missing(variable).into()),
            Authentication::LocalCredential { reference } => match credentials.read(reference) {
                Ok(Some(key)) if !key.trim().is_empty() => None,
                Ok(_) => Some(messages::management_credential_missing().into()),
                Err(_) => Some(messages::management_credential_read().into()),
            },
        }
    }
    pub(super) fn view_with_credentials(&self, credentials: &impl CredentialStore) -> View {
        let mut rows = Vec::new();
        let mut capabilities = BTreeMap::new();
        let mut access = BTreeMap::new();
        let reference = crate::models_dev::read_reference(self.store.path());
        if let Some(document) = &self.accepted {
            for (id, service) in &document.models.services {
                access.insert(
                    id.clone(),
                    (
                        self.service_unavailable(service, credentials),
                        self.catalog_for_service(id, credentials),
                    ),
                );
            }
        }
        if let Some(document) = &self.accepted {
            let service_labels = document.models.service_labels();
            for (id, profile) in &document.models.profiles {
                let service = &document.models.services[&profile.service];
                let (service_error, record) = &access[&profile.service];
                let actual = record.and_then(|record| {
                    record.models.iter().find(|model| model.id == profile.model)
                });
                let unavailable = service_error.clone();
                let evidence = crate::models_dev::lookup_from(
                    reference.as_ref(),
                    service.backend,
                    &profile.model,
                );
                let metadata = crate::model_metadata::project_with_reference(
                    service,
                    &profile.model,
                    actual,
                    evidence.as_ref(),
                );
                let effective_protocol = profile.effective_protocol_label(service);
                let unavailable = unavailable.or_else(|| metadata.refusal_for(effective_protocol));
                let capability = Self::capability_for_with_reference(
                    service,
                    profile,
                    actual,
                    reference.as_ref(),
                );
                let reasoning_available = if service.backend.is_google() {
                    capability.google_has_controls(profile.max_output_tokens)
                        || profile.reasoning != clew::ReasoningPolicy::ServiceDefault
                        || self.current_model.as_ref().is_some_and(|current| {
                            current.profile_name == *id
                                && current.reasoning != clew::ReasoningPolicy::ServiceDefault
                        })
                } else {
                    (capability.available
                        || (matches!(
                            service.backend,
                            crate::app_config::ServiceBackend::OpenaiSdk
                                | crate::app_config::ServiceBackend::OpencodeGo
                        ) && metadata.thinking.state
                            == crate::model_metadata::Support::Unknown))
                        && (effective_protocol == "chat_completions"
                            || (effective_protocol == "responses" && service.backend.is_custom())
                            || matches!(
                                service.backend,
                                crate::app_config::ServiceBackend::ChatgptSiwc
                                    | crate::app_config::ServiceBackend::OpenaiSdk
                                    | crate::app_config::ServiceBackend::DeepseekSdk
                                    | crate::app_config::ServiceBackend::MimoApiSdk
                                    | crate::app_config::ServiceBackend::MimoTokenPlanSdk
                                    | crate::app_config::ServiceBackend::OpencodeGo
                                    | crate::app_config::ServiceBackend::KimiSdk
                            ))
                };
                let policy = self
                    .remembered_policy(id, credentials)
                    .unwrap_or_else(|| profile.reasoning.clone());
                let working_reasoning = Self::working_policy_for(service, policy, &capability);
                capabilities.insert(id.clone(), capability);
                rows.push(ModelRow {
                    membership_origin: actual.and_then(|model| {
                        if crate::model_catalog::vertex_catalog::is_public_key_catalog(service) {
                            Some(crate::model_catalog::vertex_catalog::membership_reference())
                        } else {
                            model.membership_origin.clone()
                        }
                    }),
                    field_issues: crate::model_metadata::field_issues(
                        service,
                        &profile.model,
                        actual,
                    ),
                    capacity: crate::model_budget::capacity(service, &profile.model, actual),
                    id: id.clone(),
                    visible: profile.visible && service.visible,
                    label: profile.label(id).to_owned(),
                    service_label: service_labels[profile.service.as_str()].clone(),
                    service_id: profile.service.clone(),
                    uses_chatgpt_plan: service.backend
                        == crate::app_config::ServiceBackend::ChatgptSiwc,
                    directory_order: if service.backend
                        == crate::app_config::ServiceBackend::ChatgptSiwc
                    {
                        actual.and_then(|model| {
                            self.memory
                                .catalogs
                                .get(&profile.service)?
                                .models
                                .iter()
                                .position(|candidate| candidate.id == model.id)
                        })
                    } else {
                        None
                    },
                    protocol: effective_protocol.to_owned(),
                    working_reasoning,
                    reasoning_available,
                    identity: format!(
                        "{} · {} · {} [{}]",
                        service.display_name.as_deref().unwrap_or(&profile.service),
                        profile.model,
                        effective_protocol,
                        service.backend.label()
                    ),
                    current: self.current_id.as_ref() == Some(id),
                    unavailable,
                    metadata,
                    pending_update: false,
                });
            }
        }

        let mut catalogs = BTreeMap::new();
        if let Some(document) = &self.accepted {
            for id in document.models.services.keys() {
                catalogs.insert(
                    id.clone(),
                    crate::model_catalog::CatalogView {
                        candidates: document.models.services[id]
                            .backend
                            .is_custom()
                            .then(|| access[id].1)
                            .flatten()
                            .map(|catalog| {
                                catalog
                                    .models
                                    .iter()
                                    .map(|model| (model.id.clone(), model.label.clone()))
                                    .collect()
                            }),
                        insufficient_models: access[id].1.map_or(0, |record| {
                            record
                                .models
                                .iter()
                                .filter(|model| model.context == Some(1))
                                .count()
                        }),
                        updated_at_unix_seconds: access[id]
                            .1
                            .and_then(|record| record.updated_at_unix_seconds),
                        error: self.catalog_errors.get(id).map(|error| error.text.clone()),
                        loading: self
                            .catalog_job
                            .as_ref()
                            .is_some_and(|job| job.service == *id)
                            || self
                                .background_catalogs
                                .iter()
                                .any(|job| job.service == *id),
                    },
                );
            }
        }
        View {
            siwc: self.bound_account_view(),
            capabilities,
            catalogs,
            draft_probe: self.draft_probe.clone(),
            memory_notice: self.memory_notice.clone(),
            version: self.snapshot.version(),
            path: self.store.path().to_owned(),
            document: self.accepted.clone(),
            rows,
            file_error: self.file_error.clone(),
            write_error: self
                .store
                .ensure_writable()
                .err()
                .map(|error| error.message().into()),
            current_presentation: self.current_model.as_ref().map(|model| {
                let mut presentation = model.presentation();
                if let Some(display) = self
                    .accepted
                    .as_ref()
                    .and_then(|document| document.models.profiles.get(&model.profile_name))
                    .and_then(|profile| profile.display_name.as_ref())
                {
                    presentation.name = display.clone();
                }
                presentation
            }),
            current_invalid: self.current_id.is_some() && self.can_submit().is_err(),
            session_error: self.session_error.clone(),
            restart_required: self.config().is_ok_and(|config| {
                (config.parallel_tools(), config.execution_capacity()) != self.startup_tool_settings
            }),
        }
    }
}
