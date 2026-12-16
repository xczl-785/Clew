use super::*;

#[derive(Clone)]
pub(crate) struct ModelSnapshot {
    pub model: ResolvedModel,
    pub config: ProductionModelConfig,
}

impl ModelSnapshot {
    pub fn saved_identity(&self) -> clew::subagent_catalog::SavedModelIdentity {
        clew::subagent_catalog::SavedModelIdentity {
            profile_name: self.model.profile_name.clone(),
            service_id: self.model.service_id.clone(),
            model: self.model.model.clone(),
            protocol: self.model.access_settings().1,
            reasoning: self.model.reasoning.clone(),
        }
    }
    pub fn prepare(model: ResolvedModel) -> Result<Self, Text> {
        Self::prepare_with_credentials(model, &crate::credentials::SystemCredentials)
    }
    pub fn prepare_with_credentials(
        model: ResolvedModel,
        credentials: &impl crate::credentials::CredentialStore,
    ) -> Result<Self, Text> {
        let config = model.model_config_with_credentials_text(credentials)?;
        // Desktop capability projection uses the same resolved evidence as the
        // connected model transport, not a later reference refresh.
        let model =
            model.with_prepared_image_input(config.image_input(), config.supports_user_images());
        Ok(Self { model, config })
    }
}

/// Resolve the exactly recorded choice, not a different profile with a similar
/// display label. No transport/credential secret is stored in the thread.
pub(crate) fn resolve_thread_working_model(
    settings: &AppConfig,
    config_path: Option<&Path>,
    choice: &clew::subagent_catalog::SavedModelIdentity,
) -> Result<ResolvedModel, Text> {
    let mut model =
        settings.resolve_model_with_reasoning_text(&choice.profile_name, &choice.reasoning)?;
    if model.service_id != choice.service_id
        || model.model != choice.model
        || model.access_settings().1 != choice.protocol
    {
        return Err(messages::runtime_thread_model_reselect().into());
    }
    if let Some(source) = config_path {
        model = model.with_config_source(source);
    }
    Ok(model)
}
