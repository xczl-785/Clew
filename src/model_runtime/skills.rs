use super::*;

#[derive(Clone)]
pub(crate) struct SkillEnvironment {
    pub application: clew::local_data_root::LocalDataRoot,
    pub home: PathBuf,
    pub discovery_directory: PathBuf,
    pub config_path: PathBuf,
}

impl SkillEnvironment {
    pub fn session(
        &self,
        store: &JsonlThreadStore,
        settings: &AppConfig,
    ) -> Result<clew::skills::SkillsSession, Text> {
        let directory = store
            .skills_discovery_directory()
            .unwrap_or(store.repository().root());
        let canonical = std::fs::canonicalize(directory)
            .map_err(|_| Text::from(messages::skills_discovery_unavailable()))?;
        if canonical != directory
            || !canonical.starts_with(store.repository().root())
            || !canonical.is_dir()
        {
            return Err(messages::skills_discovery_unavailable().into());
        }
        self.session_at(store.repository(), directory, settings)
    }

    pub(super) fn session_at(
        &self,
        repository: &clew::RepositoryBinding,
        directory: &std::path::Path,
        startup: &AppConfig,
    ) -> Result<clew::skills::SkillsSession, Text> {
        let current = match std::fs::read_to_string(&self.config_path) {
            Ok(text) => Some(AppConfig::parse_text(&text)?),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
            Err(_) => return Err(messages::skills_config_unavailable().into()),
        };
        let settings = current.as_ref().unwrap_or(startup).skills();
        let roots = clew::skills::discover_roots(
            repository,
            directory,
            &self.home,
            &self.application,
            &settings.extra_roots,
        )
        .map_err(|error| Text::from(messages::skills_error(error.to_string())))?;
        let path = self.config_path.clone();
        clew::skills::SkillsSession::new(roots, settings.disabled.clone(), Default::default())
            .map(|session| {
                session.with_disabled_source(move || {
                    let text = std::fs::read_to_string(&path).ok()?;
                    Some(AppConfig::parse_text(&text).ok()?.skills().disabled.clone())
                })
            })
            .inspect(|session| {
                if let Err(error) = session.start_watching() {
                    tracing::warn!(event = "skills_watcher_unavailable", reason = %error);
                }
            })
            .map_err(|error| messages::skills_error(error.to_string()).into())
    }
}
