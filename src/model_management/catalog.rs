use super::*;

impl ModelManagement {
    /// Unlike the full UI view, this does not resolve any service credentials.
    pub(crate) fn desktop_catalog_status(
        &self,
        service: &str,
    ) -> (bool, Option<&'static str>, Option<u64>) {
        (
            self.catalog_job
                .as_ref()
                .is_some_and(|job| job.service == service)
                || self
                    .background_catalogs
                    .iter()
                    .any(|job| job.service == service),
            self.catalog_errors.get(service).map(|error| error.code),
            self.memory
                .catalogs
                .get(service)
                .and_then(|catalog| catalog.updated_at_unix_seconds),
        )
    }

    pub(crate) fn accepted_catalog_models(
        &self,
        service: &str,
    ) -> Option<&[crate::model_catalog::CatalogModel]> {
        self.memory
            .catalogs
            .get(service)
            .map(|catalog| catalog.models.as_slice())
    }

    pub(super) fn collect_catalog(&mut self) -> bool {
        self.collect_catalog_with_credentials(&SystemCredentials)
    }
    pub(super) fn collect_catalog_with_credentials(
        &mut self,
        credentials: &impl CredentialStore,
    ) -> bool {
        // Process one owned queue so an accepted population write can advance
        // only jobs captured against that exact prior version, including pending jobs.
        let mut queued = std::collections::VecDeque::new();
        if let Some(job) = self.catalog_job.take() {
            queued.push_back((true, job));
        }
        queued.extend(
            std::mem::take(&mut self.background_catalogs)
                .into_iter()
                .map(|job| (false, job)),
        );
        let mut pending: Vec<(bool, CatalogJob)> = Vec::new();
        let mut completed = false;
        while let Some((foreground, job)) = queued.pop_front() {
            match self.finish_catalog_job(job, credentials) {
                Ok(advance) => {
                    completed = true;
                    if let Some((before, after)) = advance {
                        for (_, job) in queued.iter_mut().chain(pending.iter_mut()) {
                            if job.version == before {
                                job.version = after.clone();
                            }
                        }
                    }
                }
                Err(job) => pending.push((foreground, job)),
            }
        }
        for (foreground, job) in pending {
            if foreground {
                self.catalog_job = Some(job);
            } else {
                self.background_catalogs.push(job);
            }
        }
        completed
    }

    #[allow(
        clippy::result_large_err,
        reason = "Pending returns its owned job for queue reinsertion; boxing would allocate on every pending poll"
    )]
    fn finish_catalog_job(
        &mut self,
        mut job: CatalogJob,
        credentials: &impl CredentialStore,
    ) -> Result<Option<(ConfigVersion, ConfigVersion)>, CatalogJob> {
        let result = match job.receiver.try_recv() {
            Ok(result) => result,
            Err(tokio::sync::oneshot::error::TryRecvError::Empty) => return Err(job),
            Err(_) => Err(messages::management_catalog_no_result().into()),
        };
        let _span = job.span.clone().entered();
        let silent = self.silent_catalog_services.remove(&job.service);
        // Re-read before accepting a completed result. This change is external
        // and must never be propagated as an owned population version advance.
        if self.reload_file().is_err() {
            tracing::warn!(
                event = "catalog_result_discarded",
                reason = "configuration_unavailable"
            );
            if !silent {
                self.catalog_errors.insert(
                    job.service,
                    messages::management_catalog_config_unavailable().into(),
                );
            }
            return Ok(None);
        }
        let mut advance = None;
        let current = self.accepted.as_ref().and_then(|document| {
            let service = document.models.services.get(&job.service)?;
            let mut scope = crate::model_catalog::CatalogScope::of_at(
                service,
                credentials,
                crate::siwc_management::accounts_root(self.store.path()),
            )
            .ok()?;
            scope.protocol = document.models.native_catalog_protocol(&job.service);
            Some(scope)
        });
        if job.cancellation.is_cancelled() {
            tracing::info!(event = "catalog_result_discarded", reason = "cancelled");
            if !silent {
                self.catalog_errors
                    .insert(job.service, messages::management_catalog_cancelled().into());
            }
        } else if self.snapshot.version() != job.version || current.as_ref() != Some(&job.scope) {
            tracing::info!(event = "catalog_result_discarded", reason = "scope_changed");
            if !silent {
                self.catalog_errors
                    .insert(job.service, messages::management_catalog_stale().into());
            }
        } else {
            match result {
                Ok(models) => {
                    tracing::debug!(
                        event = "catalog_population_decision",
                        result = if job.populate {
                            "populate_profiles"
                        } else {
                            "metadata_only"
                        }
                    );
                    let scope =
                        self.memory
                            .catalog_scope(self.store.path(), &job.service, &job.scope);
                    if job.populate {
                        let before = self.snapshot.version();
                        if let Err(error) =
                            self.populate_sdk_profiles(&job.service, &models, &scope)
                        {
                            tracing::error!(
                                event = "catalog_result_commit_failed",
                                reason = "configuration_commit"
                            );
                            if !silent {
                                self.catalog_errors.insert(job.service, error.into());
                            }
                            return Ok(None);
                        }
                        let after = self.snapshot.version();
                        if after != before {
                            advance = Some((before, after));
                        }
                    }
                    self.catalog_errors.remove(&job.service);
                    let service = job.service;
                    let old = self.memory.catalogs.insert(
                        service.clone(),
                        crate::model_memory::Catalog {
                            updated_at_unix_seconds: std::time::SystemTime::now()
                                .duration_since(std::time::UNIX_EPOCH)
                                .ok()
                                .map(|duration| duration.as_secs()),
                            scope,
                            models,
                        },
                    );
                    self.persist_cache();
                    if self.memory_notice.is_some() {
                        if let Some(previous) = old {
                            self.memory.catalogs.insert(service, previous);
                        } else {
                            self.memory.catalogs.remove(&service);
                        }
                        self.reload_committed_catalogs();
                        tracing::warn!(event = "catalog_result_discarded", reason = "cache_commit");
                    } else {
                        tracing::info!(event = "catalog_result_accepted");
                    }
                }
                Err(error) => {
                    if !silent {
                        self.catalog_errors.insert(job.service, error.into());
                    }
                }
            }
        }
        Ok(advance)
    }
    fn catalog_model(
        &self,
        id: &str,
        credentials: &impl CredentialStore,
    ) -> Option<&crate::model_catalog::CatalogModel> {
        let document = self.accepted.as_ref()?;
        let profile = document.models.profiles.get(id)?;
        self.catalog_for_service(&profile.service, credentials)?
            .models
            .iter()
            .find(|item| item.id == profile.model)
    }
    pub(super) fn catalog_for_service(
        &self,
        id: &str,
        credentials: &impl CredentialStore,
    ) -> Option<&crate::model_memory::Catalog> {
        let document = self.accepted.as_ref()?;
        let service = document.models.services.get(id)?;
        let mut scope = crate::model_catalog::CatalogScope::of_at(
            service,
            credentials,
            crate::siwc_management::accounts_root(self.store.path()),
        )
        .ok()?;
        scope.protocol = document.models.native_catalog_protocol(id);
        self.memory.catalogs.get(id).filter(|record| {
            record.scope == self.memory.catalog_scope(self.store.path(), id, &scope)
        })
    }
    pub(super) fn metadata(
        &self,
        id: &str,
        credentials: &impl CredentialStore,
    ) -> crate::model_metadata::ModelMetadata {
        let Some(document) = &self.accepted else {
            return Default::default();
        };
        let Some(profile) = document.models.profiles.get(id) else {
            return Default::default();
        };
        let service = &document.models.services[&profile.service];
        let snapshot = crate::models_dev::read_reference(self.store.path());
        let evidence =
            crate::models_dev::lookup_from(snapshot.as_ref(), service.backend, &profile.model);
        crate::model_metadata::project_with_reference(
            service,
            &profile.model,
            self.catalog_model(id, credentials),
            evidence.as_ref(),
        )
    }
    pub(super) fn capability(
        &self,
        id: &str,
        credentials: &impl CredentialStore,
    ) -> CapabilityView {
        let document = self.accepted.as_ref().expect("accepted configuration");
        let profile = &document.models.profiles[id];
        let reference = crate::models_dev::read_reference(self.store.path());
        Self::capability_for_with_reference(
            &document.models.services[&profile.service],
            profile,
            self.catalog_model(id, credentials),
            reference.as_ref(),
        )
    }
    #[cfg(test)]
    pub(crate) fn capability_for(
        service: &ServiceSettings,
        profile: &ProfileSettings,
        actual: Option<&crate::model_catalog::CatalogModel>,
    ) -> CapabilityView {
        Self::capability_for_with_reference(service, profile, actual, None)
    }
    pub(crate) fn capability_for_with_reference(
        service: &ServiceSettings,
        profile: &ProfileSettings,
        actual: Option<&crate::model_catalog::CatalogModel>,
        reference: Option<&crate::models_dev::ModelsDevSnapshot>,
    ) -> CapabilityView {
        crate::model_capabilities::effective_reasoning(
            service,
            &profile.model,
            profile.effective_protocol(service),
            &profile.responses_reasoning_levels,
            actual,
            reference,
        )
    }

    pub(crate) fn refresh_stale_catalogs(&mut self, ttl: std::time::Duration) -> usize {
        self.reload_committed_catalogs();
        if let Ok(handle) = tokio::runtime::Handle::try_current() {
            let store = self.store.clone();
            handle.spawn(async move {
                crate::models_dev::refresh_if_stale(store).await;
            });
        }
        self.refresh_stale_catalogs_with_credentials(ttl, &SystemCredentials)
    }

    pub(crate) fn refresh_stale_catalogs_with_credentials(
        &mut self,
        ttl: std::time::Duration,
        credentials: &impl CredentialStore,
    ) -> usize {
        self.collect_catalog_with_credentials(credentials);
        if self.file_error.is_some() {
            return 0;
        }
        let Some(document) = &self.accepted else {
            return 0;
        };
        let now_unix = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .ok()
            .map(|duration| duration.as_secs());
        let candidates = document
            .models
            .services
            .iter()
            .filter_map(|(id, service)| {
                if service.backend.is_custom()
                    || service.backend == crate::app_config::ServiceBackend::ChatgptSiwc
                    || matches!(service.auth, Authentication::None)
                {
                    return None;
                }
                if self
                    .catalog_job
                    .as_ref()
                    .is_some_and(|job| job.service == *id)
                    || self
                        .background_catalogs
                        .iter()
                        .any(|job| job.service == *id)
                {
                    return None;
                }
                let fresh = self
                    .catalog_for_service(id, credentials)
                    .and_then(|record| record.updated_at_unix_seconds)
                    .is_some_and(|updated| {
                        now_unix.is_some_and(|now| now.saturating_sub(updated) < ttl.as_secs())
                    });
                (!fresh).then(|| id.clone())
            })
            .collect::<Vec<_>>();
        let mut started = 0;
        for id in candidates {
            if self.start_background_catalog(&id, credentials).is_ok() {
                self.silent_catalog_services.insert(id);
                started += 1;
            }
        }
        started
    }

    pub(super) fn start_background_catalog(
        &mut self,
        id: &str,
        credentials: &impl CredentialStore,
    ) -> Result<(), Text> {
        let operation = clew::logging::new_operation_id();
        let _span =
            tracing::info_span!("background_catalog", operation_id = operation.as_str()).entered();
        if self
            .catalog_job
            .as_ref()
            .is_some_and(|job| job.service == id)
            && let Some(job) = self.catalog_job.take()
        {
            job.cancellation.cancel();
        }
        for job in self
            .background_catalogs
            .iter()
            .filter(|job| job.service == id)
        {
            job.cancellation.cancel();
        }
        self.background_catalogs.retain(|job| job.service != id);
        let document = self.document()?;
        let service = document
            .models
            .services
            .get(id)
            .ok_or_else(messages::management_service_gone)?;
        if service.backend == crate::app_config::ServiceBackend::ChatgptSiwc {
            self.store
                .ensure_writable()
                .map_err(|error| error.message())?;
        }
        let scope = crate::model_catalog::CatalogScope::of_at(
            service,
            credentials,
            crate::siwc_management::accounts_root(self.store.path()),
        )
        .map_err(|_| Text::from(messages::management_catalog_prepare_saved()))?;
        // Configuration saves remain available outside a running TUI / Tokio runtime.
        let runtime = tokio::runtime::Handle::try_current()
            .map_err(|_| messages::management_catalog_retry())?;
        let cancellation = TurnCancellation::new();
        let token = cancellation.clone();
        let captured = scope.clone();
        let store = self.store.clone();
        let (sender, receiver) = tokio::sync::oneshot::channel();
        runtime.spawn(
            async move {
                if sender
                    .send(crate::model_catalog::fetch_managed(captured, token, false, store).await)
                    .is_err()
                {
                    tracing::info!(
                        event = "catalog_result_discarded",
                        reason = "receiver_closed"
                    );
                }
            }
            .in_current_span(),
        );
        self.background_catalogs.push(CatalogJob {
            span: tracing::Span::current(),
            populate: true,
            service: id.to_owned(),
            version: self.snapshot.version(),
            scope,
            cancellation,
            receiver,
        });
        Ok(())
    }
    pub(super) fn populate_sdk_profiles(
        &mut self,
        service: &str,
        models: &[crate::model_catalog::CatalogModel],
        scope: &str,
    ) -> Result<(), Text> {
        let mut document = self.document()?;
        let before = document.models.profiles.clone();
        for model in models {
            let settings = &document.models.services[service];
            let default_automatic = settings.backend.provider().is_some();
            let protocol = settings.backend.provider().map_or(
                if settings.backend == crate::app_config::ServiceBackend::ChatgptSiwc {
                    clew::ModelProtocol::Responses
                } else if settings.backend.is_google() {
                    clew::ModelProtocol::GeminiGenerateContent
                } else {
                    clew::ModelProtocol::ChatCompletions
                },
                |provider| provider.automatic_protocol(&model.id, settings.effective_url()),
            );
            if settings
                .backend
                .provider()
                .is_some_and(|provider| !provider.supports_protocol(&model.id, protocol))
            {
                continue;
            }
            let protocol = protocol.as_str();
            if crate::model_metadata::project(
                &document.models.services[service],
                &model.id,
                Some(model),
            )
            .refusal_for(protocol)
            .is_some()
            {
                continue;
            }
            let capacity = crate::model_budget::capacity(
                &document.models.services[service],
                &model.id,
                Some(model),
            );
            let budget_scope = format!("{scope}/{}", model.id);
            let mut existing = false;
            for profile in document
                .models
                .profiles
                .values_mut()
                .filter(|profile| profile.service == service && profile.model == model.id)
            {
                existing = true;
                crate::model_budget::synchronize(profile, &capacity, &budget_scope)?;
            }
            if existing {
                continue;
            }
            if capacity.context.is_some_and(|context| context < 2) {
                continue;
            }
            let budget = crate::model_budget::initial_sdk_text(
                &document.models.services[service],
                &model.id,
                &capacity,
            )?;
            let profile = ProfileSettings {
                image_input: Default::default(),
                tool_image_input: false,
                visible: true,
                display_name: Some(model.label.clone()),
                service: service.to_owned(),
                model: model.id.clone(),
                protocol: if default_automatic {
                    "auto".to_owned()
                } else {
                    protocol.to_owned()
                },
                reasoning: if matches!(
                    document.models.services[service].backend,
                    crate::app_config::ServiceBackend::ChatgptSiwc
                        | crate::app_config::ServiceBackend::OpenaiSdk
                        | crate::app_config::ServiceBackend::OpencodeGo
                        | crate::app_config::ServiceBackend::KimiSdk
                        | crate::app_config::ServiceBackend::GlmSdk
                        | crate::app_config::ServiceBackend::MinimaxSdk
                        | crate::app_config::ServiceBackend::AnthropicSdk
                        | crate::app_config::ServiceBackend::GeminiDeveloper
                        | crate::app_config::ServiceBackend::GoogleVertex
                ) {
                    clew::ReasoningPolicy::ServiceDefault
                } else {
                    clew::ReasoningPolicy::Off
                },
                responses_reasoning_levels: Vec::new(),
                context_mode: crate::app_config::BudgetMode::Auto,
                compact_threshold_mode: crate::app_config::BudgetMode::Auto,
                automatic_context_scope: Some(budget_scope),
                automatic_context_origin: if capacity.context.is_some() {
                    capacity.context_origin
                } else {
                    crate::model_budget::CapacityOrigin::Fallback
                },
                context_window_tokens: budget.context,
                max_output_tokens: budget.output,
                output_reserve_tokens: budget.output,
                compact_threshold_tokens: budget.compact_threshold,
                connect_timeout_seconds: 15,
                read_timeout_seconds: 300,
                wait_notice_seconds: 30,
                request_deadline_seconds: 300,
            };
            let id = fresh_id("model", document.models.profiles.keys());
            document.models.profiles.insert(id, profile);
        }
        if document.models.profiles != before {
            self.save_document(&document)?;
        }
        Ok(())
    }
}
