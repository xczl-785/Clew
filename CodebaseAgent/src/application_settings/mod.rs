//! User interface preferences, independent of model configuration and Thread facts.
use crate::i18n::{LocaleSnapshot, Message, messages};
use std::{
    fs,
    io::{ErrorKind, Write},
    path::PathBuf,
};
pub mod startup;
pub mod system_language;
pub type SharedLanguage = std::sync::Arc<std::sync::Mutex<LanguageController>>;

pub struct LanguageController {
    pub selection: LanguageSelection,
    store: Option<SettingsStore>,
    baseline: Result<SettingsSnapshot, SettingsError>,
}
impl LanguageController {
    pub fn new(
        root: Option<&crate::local_data_root::LocalDataRoot>,
        explicit: Option<&str>,
        environment: Option<&str>,
        system: &[String],
    ) -> Result<Self, Message> {
        let store = root.map(|root| SettingsStore::new(root.path(), None));
        let baseline = store
            .as_ref()
            .ok_or(SettingsError::Unreadable)
            .and_then(SettingsStore::load);
        let saved = baseline
            .as_ref()
            .ok()
            .filter(|snapshot| snapshot.bytes.is_some())
            .and_then(SettingsSnapshot::preference);
        let mut selection = resolve_language(explicit, environment, saved, system)?;
        if let Err(error) = baseline {
            selection.warnings.push(error.message());
        }
        Ok(Self {
            selection,
            store,
            baseline,
        })
    }
    pub fn temporary(locale: &str) -> Self {
        Self::new(None, Some(locale), None, &[]).expect("a registered temporary language")
    }
    pub fn bind_repository(&mut self, repository: PathBuf) {
        if let Some(store) = &mut self.store {
            store.repository = Some(repository);
        }
    }
    pub fn apply(&mut self, preference: &str) -> Result<(), SettingsError> {
        let baseline = self.baseline.as_ref().map_err(|error| *error)?;
        let store = self.store.as_ref().ok_or(SettingsError::Unreadable)?;
        let saved = store.save(baseline, preference)?;
        let mut selection =
            resolve_language(Some(preference), None, None, &system_language::detect())
                .map_err(|_| SettingsError::Invalid)?;
        selection.source = LanguageSource::Selection;
        selection.locale = selection
            .locale
            .with_revision(self.selection.locale.revision().wrapping_add(1));
        self.baseline = Ok(saved);
        self.selection = selection;
        Ok(())
    }
    pub fn reload(&mut self) -> Result<(), SettingsError> {
        let baseline = self
            .store
            .as_ref()
            .ok_or(SettingsError::Unreadable)?
            .load()?;
        let mut selection = resolve_language(
            None,
            None,
            baseline.preference(),
            &system_language::detect(),
        )
        .map_err(|_| SettingsError::Invalid)?;
        selection.locale = selection
            .locale
            .with_revision(self.selection.locale.revision().wrapping_add(1));
        self.baseline = Ok(baseline);
        self.selection = selection;
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SettingsError {
    Invalid,
    Conflict,
    Busy,
    Protected,
    WriteFailed,
    Unreadable,
}
impl SettingsError {
    pub fn message(self) -> Message {
        match self {
            Self::Conflict => messages::settings_conflict(),
            Self::Protected => messages::settings_write_protected(),
            Self::Invalid | Self::Unreadable => messages::settings_invalid(),
            _ => messages::settings_write_failed(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct SettingsSnapshot {
    document: serde_json::Value,
    bytes: Option<Vec<u8>>,
}
impl SettingsSnapshot {
    /// Opaque revision for UI clients of the same settings owner.
    pub fn version(&self) -> String {
        let bytes = self.bytes.as_deref().unwrap_or(b"");
        ring::digest::digest(&ring::digest::SHA256, bytes)
            .as_ref()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect()
    }

    pub fn preference(&self) -> Option<&str> {
        self.document["ui"]["language"].as_str()
    }
}

#[derive(Clone)]
pub struct SettingsStore {
    root: PathBuf,
    repository: Option<PathBuf>,
}
impl SettingsStore {
    pub fn new(root: impl Into<PathBuf>, repository: Option<PathBuf>) -> Self {
        Self {
            root: root.into(),
            repository,
        }
    }
    pub fn path(&self) -> PathBuf {
        self.root.join("settings.json")
    }
    pub fn load(&self) -> Result<SettingsSnapshot, SettingsError> {
        let bytes = self.read_bytes()?;
        let document = match &bytes {
            None => serde_json::json!({"schema_version":1,"ui":{"language":"auto"}}),
            Some(bytes) => serde_json::from_slice(bytes).map_err(|_| SettingsError::Invalid)?,
        };
        if document["schema_version"] != 1
            || !document["ui"].is_object()
            || !document["ui"]["language"].is_string()
        {
            return Err(SettingsError::Invalid);
        }
        Ok(SettingsSnapshot { document, bytes })
    }
    fn read_bytes(&self) -> Result<Option<Vec<u8>>, SettingsError> {
        match fs::symlink_metadata(self.path()) {
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
            Ok(metadata)
                if metadata.is_file()
                    && !metadata.file_type().is_symlink()
                    && metadata.len() <= 64 * 1024 => {}
            _ => return Err(SettingsError::Unreadable),
        }
        fs::read(self.path())
            .map(Some)
            .map_err(|_| SettingsError::Unreadable)
    }
    fn guard(&self) -> Result<(), SettingsError> {
        let canonical = crate::state_files::canonicalize_with_missing_tail(&self.root)
            .map_err(|_| SettingsError::Protected)?;
        if let Some(repository) = &self.repository {
            let repository = crate::state_files::canonicalize_with_missing_tail(repository)
                .map_err(|_| SettingsError::Protected)?;
            if canonical.starts_with(repository) {
                return Err(SettingsError::Protected);
            }
        }
        for path in [self.path(), self.root.join("settings.json.lock")] {
            match fs::symlink_metadata(&path) {
                Ok(metadata) if metadata.file_type().is_symlink() => {
                    return Err(SettingsError::Protected);
                }
                Ok(_) => {
                    let resolved = fs::canonicalize(path).map_err(|_| SettingsError::Protected)?;
                    if resolved.parent() != Some(canonical.as_path()) {
                        return Err(SettingsError::Protected);
                    }
                }
                Err(error) if error.kind() == ErrorKind::NotFound => {}
                Err(_) => return Err(SettingsError::Protected),
            }
        }
        Ok(())
    }
    pub fn save(
        &self,
        snapshot: &SettingsSnapshot,
        preference: &str,
    ) -> Result<SettingsSnapshot, SettingsError> {
        let preference = canonical_preference(preference).ok_or(SettingsError::Invalid)?;
        self.guard()?;
        fs::create_dir_all(&self.root).map_err(|_| SettingsError::WriteFailed)?;
        self.guard()?;
        let _lock = crate::thread_store::acquire_thread_lock(&self.path())
            .map_err(|_| SettingsError::Busy)?;
        self.guard()?;
        if self.read_bytes()? != snapshot.bytes {
            return Err(SettingsError::Conflict);
        }
        let mut document = snapshot.document.clone();
        document["ui"]["language"] = preference.into();
        let mut bytes = serde_json::to_vec_pretty(&document).map_err(|_| SettingsError::Invalid)?;
        bytes.push(b'\n');
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let temporary = self.root.join(format!(
            "settings.tmp-{}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_err(|_| SettingsError::WriteFailed)?
                .as_nanos(),
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        let result = (|| {
            let mut file = fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&temporary)
                .map_err(|_| SettingsError::WriteFailed)?;
            file.write_all(&bytes)
                .and_then(|_| file.sync_all())
                .map_err(|_| SettingsError::WriteFailed)?;
            drop(file);
            self.guard()?;
            if self.read_bytes()? != snapshot.bytes {
                return Err(SettingsError::Conflict);
            }
            crate::state_files::replace(&temporary, &self.path())
                .map_err(|_| SettingsError::WriteFailed)?;
            Ok(SettingsSnapshot {
                document,
                bytes: Some(bytes),
            })
        })();
        if result.is_err() {
            let _ = fs::remove_file(temporary);
        }
        result
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LanguageSource {
    Command,
    Environment,
    Settings,
    System,
    Selection,
}
impl LanguageSource {
    pub fn message(self) -> Message {
        match self {
            Self::Command => messages::language_source_command(),
            Self::Environment => messages::language_source_environment(),
            Self::Settings => messages::language_source_settings(),
            Self::System => messages::language_source_system(),
            Self::Selection => messages::language_source_selection(),
        }
    }
}
#[derive(Clone, Debug)]
pub struct LanguageSelection {
    pub preference: String,
    pub source: LanguageSource,
    pub locale: LocaleSnapshot,
    pub warnings: Vec<Message>,
}

pub fn canonical_preference(value: &str) -> Option<String> {
    if value.eq_ignore_ascii_case("auto") {
        Some("auto".into())
    } else {
        crate::i18n::match_locale(value).map(str::to_owned)
    }
}

pub fn resolve_language(
    explicit: Option<&str>,
    environment: Option<&str>,
    saved: Option<&str>,
    system: &[String],
) -> Result<LanguageSelection, Message> {
    let mut warnings = Vec::new();
    let (preference, source) = if let Some(explicit) = explicit {
        (
            canonical_preference(explicit).ok_or_else(|| {
                messages::language_invalid(
                    std::iter::once("auto")
                        .chain(
                            crate::i18n::locales()
                                .iter()
                                .map(|locale| locale.id.as_str()),
                        )
                        .collect::<Vec<_>>()
                        .join(", "),
                    explicit,
                )
            })?,
            LanguageSource::Command,
        )
    } else if let Some(environment) = environment.filter(|value| !value.is_empty()) {
        if let Some(preference) = canonical_preference(environment) {
            (preference, LanguageSource::Environment)
        } else {
            warnings.push(messages::language_invalid_env());
            saved_preference(saved, &mut warnings)
        }
    } else {
        saved_preference(saved, &mut warnings)
    };
    let id = if preference == "auto" {
        system
            .iter()
            .find_map(|value| crate::i18n::match_locale(value))
            .unwrap_or("en")
    } else {
        &preference
    };
    let locale = LocaleSnapshot::new(id).expect("registered locale or required English fallback");
    Ok(LanguageSelection {
        preference,
        source,
        locale,
        warnings,
    })
}

fn saved_preference(saved: Option<&str>, warnings: &mut Vec<Message>) -> (String, LanguageSource) {
    match saved {
        Some(value) => match canonical_preference(value) {
            Some(preference) => (preference, LanguageSource::Settings),
            None => {
                warnings.push(messages::settings_invalid());
                ("auto".into(), LanguageSource::System)
            }
        },
        None => ("auto".into(), LanguageSource::System),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    struct Case(PathBuf);
    impl Case {
        fn new() -> Self {
            let path = std::env::temp_dir().join(format!(
                "codebase-language-settings-{}-{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            ));
            std::fs::create_dir_all(&path).unwrap();
            Self(path)
        }
    }
    impl Drop for Case {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    #[test]
    fn auto_is_an_explicit_override_and_invalid_sources_have_distinct_policy() {
        let system = vec!["fr-FR".into(), "zh-HK".into()];
        let selected = resolve_language(Some("auto"), Some("en"), Some("en"), &system).unwrap();
        assert_eq!(selected.locale.id(), "zh-Hant");
        assert_eq!(selected.source, LanguageSource::Command);
        assert_eq!(selected.preference, "auto");
        assert!(resolve_language(Some("ja"), None, None, &system).is_err());
        let selected = resolve_language(None, Some("ja"), Some("zh-CN"), &system).unwrap();
        assert_eq!(selected.locale.id(), "zh-Hans");
        assert_eq!(selected.warnings.len(), 1);
    }
    #[test]
    fn settings_save_is_versioned_and_does_not_create_on_read() {
        let case = Case::new();
        let store = SettingsStore::new(case.0.join("data"), None);
        let first = store.load().unwrap();
        assert!(!store.path().exists());
        let saved = store.save(&first, "zh-Hant").unwrap();
        assert_eq!(saved.preference(), Some("zh-Hant"));
        assert_eq!(store.load().unwrap().preference(), Some("zh-Hant"));
        assert_eq!(
            store.save(&first, "en").unwrap_err(),
            SettingsError::Conflict
        );
    }
    #[test]
    fn corrupt_and_read_only_repository_preferences_are_not_overwritten() {
        let case = Case::new();
        let store = SettingsStore::new(case.0.clone(), None);
        std::fs::write(store.path(), b"corrupt original").unwrap();
        assert_eq!(store.load().unwrap_err(), SettingsError::Invalid);
        assert_eq!(std::fs::read(store.path()).unwrap(), b"corrupt original");
        let guarded = SettingsStore::new(case.0.join("repo/data"), Some(case.0.join("repo")));
        std::fs::create_dir_all(case.0.join("repo")).unwrap();
        let snapshot = guarded.load().unwrap();
        assert_eq!(
            guarded.save(&snapshot, "en").unwrap_err(),
            SettingsError::Protected
        );
        assert!(!guarded.path().exists());
    }
    #[test]
    fn failed_save_does_not_publish_locale_and_reload_recovers_a_conflict() {
        let case = Case::new();
        let store = SettingsStore::new(case.0.clone(), None);
        let snapshot = store.load().unwrap();
        let mut controller = LanguageController {
            selection: resolve_language(Some("en"), None, None, &[]).unwrap(),
            store: Some(store.clone()),
            baseline: Ok(snapshot.clone()),
        };
        let external = store.save(&snapshot, "zh-Hans").unwrap();
        assert_eq!(controller.apply("zh-Hant"), Err(SettingsError::Conflict));
        assert_eq!(controller.selection.locale.id(), "en");
        assert_eq!(controller.selection.locale.revision(), 0);
        controller.reload().unwrap();
        assert_eq!(controller.selection.locale.id(), "zh-Hans");
        controller.apply("zh-Hant").unwrap();
        assert_eq!(controller.selection.locale.id(), "zh-Hant");
        assert_eq!(controller.selection.source, LanguageSource::Selection);
        assert_eq!(controller.selection.locale.revision(), 2);
        assert_ne!(store.load().unwrap().bytes, external.bytes);
    }
    #[test]
    fn save_preserves_unrelated_settings_and_refuses_future_schema() {
        let case = Case::new();
        let store = SettingsStore::new(case.0.clone(), None);
        fs::write(
            store.path(),
            br#"{"schema_version":1,"ui":{"language":"en","font":"keep"},"other":{"value":7}}"#,
        )
        .unwrap();
        let saved = store.save(&store.load().unwrap(), "zh-Hant").unwrap();
        assert_eq!(saved.document["ui"]["font"], "keep");
        assert_eq!(saved.document["other"]["value"], 7);
        let future = br#"{"schema_version":99,"ui":{"language":"en"}}"#;
        fs::write(store.path(), future).unwrap();
        assert_eq!(store.load().unwrap_err(), SettingsError::Invalid);
        assert_eq!(
            store.save(&saved, "en").unwrap_err(),
            SettingsError::Conflict
        );
        assert_eq!(fs::read(store.path()).unwrap(), future);
    }
}
