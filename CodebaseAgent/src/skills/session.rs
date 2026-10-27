use super::*;
use crate::TurnCancellation;
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    sync::{Arc, RwLock},
};

/// The displayed metadata belongs to this identity; refresh must not silently rebind it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SkillSelection {
    pub id: PathBuf,
    pub name: String,
    pub description: String,
    pub allow_implicit_invocation: bool,
}

impl SkillSelection {
    pub fn from_entry(entry: &SkillEntry) -> Self {
        Self {
            id: entry.package.id().path().to_owned(),
            name: entry.package.name().to_owned(),
            description: entry.package.description().to_owned(),
            allow_implicit_invocation: entry.package.allows_implicit_invocation(),
        }
    }
    fn matches(&self, entry: &SkillEntry) -> bool {
        *self == Self::from_entry(entry)
    }
}

#[derive(Debug, Clone)]
pub struct PreparedSkills {
    pub contexts: Vec<SkillContext>,
    pub selections: Vec<SkillSelection>,
    generation: u64,
}

#[derive(Debug, Clone)]
pub struct SkillsSession {
    state: Arc<RwLock<State>>,
}

#[derive(Debug, Clone)]
struct State {
    roots: Vec<SkillRoot>,
    disabled: Vec<PathBuf>,
    limits: SkillLimits,
    catalog: Option<SkillCatalog>,
    authorization: Vec<SkillSelection>,
    generation: u64,
    refresh_requested: bool,
}

#[derive(Debug, Clone)]
pub struct SkillRevalidation {
    pub valid: Vec<SkillUse>,
    pub invalid: Vec<SkillUse>,
    pub unavailable: Vec<SkillUse>,
    pub explicit_error: Option<SkillError>,
}

impl SkillsSession {
    /// Construction does no filesystem work. Discovery belongs in a supervised worker.
    pub fn new(
        roots: Vec<SkillRoot>,
        disabled: Vec<PathBuf>,
        limits: SkillLimits,
    ) -> Result<Self, SkillError> {
        limits.validate()?;
        Ok(Self {
            state: Arc::new(RwLock::new(State {
                roots,
                disabled,
                limits,
                catalog: None,
                authorization: Vec::new(),
                generation: 0,
                refresh_requested: true,
            })),
        })
    }
    pub fn discover(&self, cancellation: &TurnCancellation) -> Result<SkillCatalog, SkillError> {
        let state = self.state.read().expect("skills state poisoned").clone();
        SkillCatalog::discover(&state.roots, &state.disabled, state.limits, cancellation)
    }
    /// Only the owner of the accepted worker result commits discovery.
    pub fn install_catalog(&self, catalog: SkillCatalog) {
        let mut state = self.state.write().expect("skills state poisoned");
        state.catalog = Some(catalog);
    }
    pub fn catalog(&self) -> Option<SkillCatalog> {
        self.state
            .read()
            .expect("skills state poisoned")
            .catalog
            .clone()
    }
    pub fn request_refresh(&self) {
        self.state
            .write()
            .expect("skills state poisoned")
            .refresh_requested = true;
    }
    pub fn take_refresh_request(&self) -> bool {
        std::mem::take(
            &mut self
                .state
                .write()
                .expect("skills state poisoned")
                .refresh_requested,
        )
    }
    pub fn disabled(&self) -> Vec<PathBuf> {
        self.state
            .read()
            .expect("skills state poisoned")
            .disabled
            .clone()
    }
    pub fn set_enabled(&self, id: PathBuf, enabled: bool) {
        let mut state = self.state.write().expect("skills state poisoned");
        state.disabled.retain(|path| path != &id);
        if !enabled {
            state.disabled.push(id);
        }
        state.generation = state.generation.wrapping_add(1);
        state.refresh_requested = true;
    }
    /// Child sessions discover independently and never inherit explicit permission.
    pub fn fork(&self) -> Self {
        let mut state = self.state.read().expect("skills state poisoned").clone();
        state.authorization.clear();
        state.refresh_requested = true;
        Self {
            state: Arc::new(RwLock::new(state)),
        }
    }
    pub fn clear_turn_authorization(&self) {
        let mut state = self.state.write().expect("skills state poisoned");
        state.authorization.clear();
        state.generation = state.generation.wrapping_add(1);
    }
    pub fn render_catalog(&self) -> Result<String, SkillError> {
        let state = self.state.read().expect("skills state poisoned");
        let catalog = state
            .catalog
            .as_ref()
            .ok_or(SkillError::IncompleteCatalog)?;
        let entries: Vec<_> = catalog.entries().iter().filter(|entry| entry.enabled && !state.disabled.contains(&entry.package.id().path().to_owned()) && entry.package.allows_implicit_invocation()).map(|entry| serde_json::json!({"id":entry.package.id().path(),"name":entry.package.name(),"description":entry.package.description(),"source":format!("{:?}",entry.source)})).collect();
        let diagnostics: Vec<_> = catalog
            .diagnostics()
            .iter()
            .map(|d| serde_json::json!({"path":d.path,"error":d.error.to_string()}))
            .collect();
        let text = serde_json::json!({"complete":catalog.is_complete(),"skills":entries,"diagnostics":diagnostics,"diagnostics_truncated":catalog.diagnostics_truncated()}).to_string();
        if text.len() > state.limits.max_catalog_bytes {
            Err(SkillError::FileTooLarge)
        } else {
            Ok(text)
        }
    }
    pub fn resolve_mentions(&self, text: &str) -> Result<Vec<SkillSelection>, SkillError> {
        self.select_input(text, &[])
    }
    pub fn select_input(
        &self,
        text: &str,
        choices: &[SkillSelection],
    ) -> Result<Vec<SkillSelection>, SkillError> {
        let names = super::input::skill_mentions(text);
        if names.is_empty() && choices.is_empty() {
            return Ok(Vec::new());
        }
        let state = self.state.read().expect("skills state poisoned");
        let catalog = state
            .catalog
            .as_ref()
            .ok_or(SkillError::IncompleteCatalog)?;
        let mut selections = Vec::new();
        let mut seen = HashSet::new();
        for choice in choices {
            // Validate every attached identity before deduplication. A stale choice
            // must not disappear behind another choice for the same name or path.
            validate_selection(&state, choice)?;
            if seen.insert(choice.id.clone()) {
                selections.push(choice.clone());
            }
        }
        for name in names {
            // The visible token of a structured selection is a label, not a new
            // name lookup that could become ambiguous or bind to another package.
            if choices.iter().any(|choice| choice.name == name) {
                continue;
            }
            let selection =
                SkillSelection::from_entry(catalog.select_name(&name, SkillAccess::Explicit)?);
            validate_selection(&state, &selection)?;
            if seen.insert(selection.id.clone()) {
                selections.push(selection);
            }
        }
        Ok(selections)
    }
    pub fn validate_selections(&self, selections: &[SkillSelection]) -> Result<(), SkillError> {
        let state = self.state.read().expect("skills state poisoned");
        for selection in selections {
            validate_selection(&state, selection)?;
        }
        Ok(())
    }
    /// A failed group yields no partial contexts and grants no authorization.
    pub fn prepare_explicit(
        &self,
        selections: &[SkillSelection],
        cancellation: &TurnCancellation,
    ) -> Result<PreparedSkills, SkillError> {
        let state = self.state.read().expect("skills state poisoned").clone();
        if cancellation.is_cancelled() {
            return Err(SkillError::Cancelled);
        }
        let mut seen = HashSet::new();
        let mut contexts = Vec::new();
        let mut accepted = Vec::new();
        let mut total_bytes = 0usize;
        for selection in selections {
            if !seen.insert(&selection.id) {
                continue;
            }
            let entry = validate_selection(&state, selection)?;
            let document = state
                .catalog
                .as_ref()
                .ok_or(SkillError::IncompleteCatalog)?
                .read_main(entry.package.id(), SkillAccess::Explicit, cancellation)?;
            // Policy is selection metadata too, including an implicit -> explicit transition.
            if document.package().allows_implicit_invocation()
                != selection.allow_implicit_invocation
            {
                return Err(SkillError::SelectionChanged);
            }
            let context = SkillContext {
                usage: usage(entry),
                content: document.content().to_owned(),
            };
            total_bytes = total_bytes
                .checked_add(
                    serde_json::to_vec(&context)
                        .map_err(|_| SkillError::UnsupportedPath)?
                        .len(),
                )
                .ok_or(SkillError::FileTooLarge)?;
            if total_bytes > 512 * 1024 {
                return Err(SkillError::FileTooLarge);
            }
            contexts.push(context);
            accepted.push(selection.clone());
        }
        if cancellation.is_cancelled() {
            return Err(SkillError::Cancelled);
        }
        Ok(PreparedSkills {
            contexts,
            selections: accepted,
            generation: state.generation,
        })
    }
    /// Call only after contexts have passed capacity and durable acceptance checks.
    pub fn accept_explicit(&self, prepared: &PreparedSkills) -> Result<(), SkillError> {
        let mut state = self.state.write().expect("skills state poisoned");
        if state.generation != prepared.generation {
            return Err(SkillError::SelectionChanged);
        }
        for selection in &prepared.selections {
            validate_selection(&state, selection)?;
        }
        for selection in &prepared.selections {
            if !state.authorization.iter().any(|old| old.id == selection.id) {
                state.authorization.push(selection.clone());
            }
        }
        Ok(())
    }
    pub fn read_main(
        &self,
        id: &Path,
        cancellation: &TurnCancellation,
    ) -> Result<SkillContext, SkillError> {
        let state = self.state.read().expect("skills state poisoned").clone();
        let (entry, access) = read_access(&state, id)?;
        let document =
            state
                .catalog
                .as_ref()
                .unwrap()
                .read_main(entry.package.id(), access, cancellation)?;
        if access == SkillAccess::Explicit
            && document.package().allows_implicit_invocation()
                != entry.package.allows_implicit_invocation()
        {
            return Err(SkillError::SelectionChanged);
        }
        Ok(SkillContext {
            usage: usage(entry),
            content: document.content().to_owned(),
        })
    }
    pub fn read_resource(
        &self,
        id: &Path,
        relative: &Path,
        start: usize,
        end: usize,
        cancellation: &TurnCancellation,
    ) -> Result<SkillResource, SkillError> {
        let state = self.state.read().expect("skills state poisoned").clone();
        let (entry, access) = read_access(&state, id)?;
        let current =
            state
                .catalog
                .as_ref()
                .unwrap()
                .read_main(entry.package.id(), access, cancellation)?;
        if access == SkillAccess::Explicit
            && current.package().allows_implicit_invocation()
                != entry.package.allows_implicit_invocation()
        {
            return Err(SkillError::SelectionChanged);
        }
        let resource =
            super::package::read_resource(current.package(), relative, start, end, &state.limits)?;
        if cancellation.is_cancelled() {
            return Err(SkillError::Cancelled);
        }
        Ok(resource)
    }
    /// Metadata only: discovery already checked packages, no body reload for all used items.
    pub fn revalidate_used(&self, used: &[SkillUse]) -> SkillRevalidation {
        let state = self.state.read().expect("skills state poisoned");
        let mut result = SkillRevalidation {
            valid: Vec::new(),
            invalid: Vec::new(),
            unavailable: Vec::new(),
            explicit_error: None,
        };
        for item in used {
            match availability(&state, &item.id) {
                Ok(()) => result.valid.push(item.clone()),
                Err(SkillError::IncompleteCatalog | SkillError::Io(_)) => {
                    result.unavailable.push(item.clone())
                }
                Err(_) => result.invalid.push(item.clone()),
            }
        }
        for selection in &state.authorization {
            if let Err(error) = validate_selection(&state, selection) {
                result.explicit_error = Some(error);
                break;
            }
        }
        result
    }
    pub fn validate_current_authorization(&self) -> Result<(), SkillError> {
        let state = self.state.read().expect("skills state poisoned");
        for selection in &state.authorization {
            availability(&state, &selection.id)?;
            validate_selection(&state, selection)?;
        }
        Ok(())
    }
    pub fn revalidate_manifest(
        &self,
        manifest: &SkillUsageManifest,
        cancellation: &TurnCancellation,
    ) -> Result<SkillUsageManifest, SkillError> {
        if cancellation.is_cancelled() {
            return Err(SkillError::Cancelled);
        }
        self.validate_current_authorization()?;
        let state = self.state.read().expect("skills state poisoned");
        let mut updated = manifest.clone();
        updated
            .items
            .retain_mut(|item| match availability(&state, &item.usage.id) {
                Ok(()) => {
                    item.status = SkillUsageStatus::Available;
                    true
                }
                Err(SkillError::IncompleteCatalog | SkillError::Io(_)) => {
                    item.status = SkillUsageStatus::Unverified;
                    true
                }
                Err(_) => false,
            });
        updated.bound();
        if cancellation.is_cancelled() {
            return Err(SkillError::Cancelled);
        }
        Ok(updated)
    }
}

fn usage(entry: &SkillEntry) -> SkillUse {
    SkillUse {
        id: entry.package.id().path().to_owned(),
        name: entry.package.name().to_owned(),
        source: format!("{:?}", entry.source),
    }
}
fn validate_selection<'a>(
    state: &'a State,
    selection: &SkillSelection,
) -> Result<&'a SkillEntry, SkillError> {
    if state.disabled.contains(&selection.id) {
        return Err(SkillError::Disabled);
    }
    let entry = state
        .catalog
        .as_ref()
        .ok_or(SkillError::IncompleteCatalog)?
        .select_path(&selection.id, SkillAccess::Explicit)?;
    if !selection.matches(entry) {
        return Err(SkillError::SelectionChanged);
    }
    Ok(entry)
}
fn read_access<'a>(
    state: &'a State,
    id: &Path,
) -> Result<(&'a SkillEntry, SkillAccess), SkillError> {
    if state.disabled.iter().any(|path| path == id) {
        return Err(SkillError::Disabled);
    }
    if let Some(selection) = state
        .authorization
        .iter()
        .find(|selection| selection.id == id)
    {
        return Ok((validate_selection(state, selection)?, SkillAccess::Explicit));
    }
    Ok((
        state
            .catalog
            .as_ref()
            .ok_or(SkillError::IncompleteCatalog)?
            .select_path(id, SkillAccess::Implicit)?,
        SkillAccess::Implicit,
    ))
}
fn availability(state: &State, id: &Path) -> Result<(), SkillError> {
    if state.disabled.iter().any(|path| path == id) {
        return Err(SkillError::Disabled);
    }
    let catalog = state
        .catalog
        .as_ref()
        .ok_or(SkillError::IncompleteCatalog)?;
    if let Some(entry) = catalog
        .entries()
        .iter()
        .find(|entry| entry.package.id().path() == id)
    {
        return if entry.enabled {
            Ok(())
        } else {
            Err(SkillError::Disabled)
        };
    }
    if let Some(diagnostic) = catalog.diagnostics().iter().find(|d| d.path == id) {
        return Err(if diagnostic.error == SkillError::NotFound {
            SkillError::IncompleteCatalog
        } else {
            diagnostic.error
        });
    }
    if catalog.is_complete() {
        Err(SkillError::UnknownSkill)
    } else {
        Err(SkillError::IncompleteCatalog)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        fs,
        sync::atomic::{AtomicU64, Ordering},
    };
    static NEXT: AtomicU64 = AtomicU64::new(0);
    struct Fixture(PathBuf);
    impl Fixture {
        fn new() -> Self {
            let path = std::env::temp_dir().join(format!(
                "skill-session-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }
        fn skill(&self, directory: &str, name: &str, implicit: bool) -> PathBuf {
            let root = self.0.join(directory);
            fs::create_dir_all(root.join("agents")).unwrap();
            fs::write(
                root.join("SKILL.md"),
                format!("---\nname: {name}\ndescription: method {name}\n---\nVersion one"),
            )
            .unwrap();
            fs::write(
                root.join("agents/openai.yaml"),
                format!("policy:\n  allow_implicit_invocation: {implicit}\n"),
            )
            .unwrap();
            root.join("SKILL.md").canonicalize().unwrap()
        }
        fn session(&self) -> SkillsSession {
            let session = SkillsSession::new(
                vec![SkillRoot {
                    path: self.0.clone(),
                    source: SkillSource::Extra,
                }],
                vec![],
                SkillLimits::default(),
            )
            .unwrap();
            session.take_refresh_request();
            session.install_catalog(session.discover(&TurnCancellation::new()).unwrap());
            session
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    #[test]
    fn display_refresh_preserves_selection_and_invalid_interface_recovers() {
        let f = Fixture::new();
        let id = f.skill("first", "review", false);
        let session = f.session();
        let choice = SkillSelection::from_entry(&session.catalog().unwrap().entries()[0]);
        let config = id.parent().unwrap().join("agents/openai.yaml");
        fs::write(&config, "interface:\n  display_name: 架构检查\n  short_description: 检查依赖\npolicy:\n  allow_implicit_invocation: false\n").unwrap();
        let cancellation = TurnCancellation::new();
        session.install_catalog(session.discover(&cancellation).unwrap());
        assert_eq!(
            session.catalog().unwrap().entries()[0]
                .package
                .display_name(),
            "架构检查"
        );
        assert_eq!(
            session
                .select_input("$review", std::slice::from_ref(&choice))
                .unwrap(),
            [choice.clone()]
        );
        assert!(
            session
                .prepare_explicit(std::slice::from_ref(&choice), &cancellation)
                .is_ok()
        );
        fs::write(&config, "interface: {display_name: []}").unwrap();
        session.install_catalog(session.discover(&cancellation).unwrap());
        assert!(session.catalog().unwrap().entries().is_empty());
        assert!(
            session
                .catalog()
                .unwrap()
                .diagnostics()
                .iter()
                .any(|d| d.error == SkillError::InvalidInterface)
        );
        assert!(
            session
                .select_input("$review", std::slice::from_ref(&choice))
                .is_err()
        );
        fs::write(&config, "policy: {allow_implicit_invocation: false}").unwrap();
        session.install_catalog(session.discover(&cancellation).unwrap());
        assert_eq!(
            session.catalog().unwrap().entries()[0]
                .package
                .display_name(),
            "review"
        );
        assert!(session.select_input("$review", &[choice]).is_ok());
    }

    #[test]
    fn structured_selection_resolves_same_name_by_identity_and_deduplicates() {
        let f = Fixture::new();
        let first = f.skill("first", "review", false);
        f.skill("second", "review", false);
        let session = f.session();
        let catalog = session.catalog().unwrap();
        let choice = SkillSelection::from_entry(
            catalog
                .entries()
                .iter()
                .find(|entry| entry.package.id().path() == first)
                .unwrap(),
        );
        assert_eq!(
            session
                .select_input("Use $review", &[choice.clone(), choice.clone()])
                .unwrap(),
            [choice]
        );
    }
    #[test]
    fn invalid_structured_identity_never_falls_back_to_valid_same_name() {
        let f = Fixture::new();
        f.skill("valid", "review", true);
        let session = f.session();
        let valid = session.resolve_mentions("$review").unwrap().remove(0);
        let mut invalid = valid.clone();
        invalid.id = f.0.join("missing/SKILL.md");
        assert_eq!(
            session
                .select_input("Use $review", &[invalid.clone()])
                .unwrap_err(),
            SkillError::UnknownSkill
        );
        assert_eq!(
            session
                .select_input("Use $review", &[valid.clone(), invalid])
                .unwrap_err(),
            SkillError::UnknownSkill
        );
        // A duplicate identity with stale metadata also cannot be discarded first.
        let mut stale = valid.clone();
        stale.description = "old metadata".into();
        assert_eq!(
            session
                .select_input("Use $review", &[valid, stale])
                .unwrap_err(),
            SkillError::SelectionChanged
        );
    }
    #[test]
    fn bare_same_name_mention_remains_ambiguous() {
        let f = Fixture::new();
        f.skill("first", "review", true);
        f.skill("second", "review", true);
        let session = f.session();
        assert_eq!(
            session.select_input("$review", &[]).unwrap_err(),
            SkillError::AmbiguousName
        );
    }
    #[test]
    fn explicit_authorization_requires_accepted_complete_group_and_expires_next_turn() {
        let f = Fixture::new();
        let id = f.skill("one", "one", false);
        let second = f.skill("two", "two", true);
        let session = f.session();
        let token = TurnCancellation::new();
        let choices = session.resolve_mentions("$one $two").unwrap();
        assert_eq!(
            session.read_main(&id, &token).unwrap_err(),
            SkillError::ExplicitOnly
        );
        fs::remove_file(&second).unwrap();
        assert_eq!(
            session.prepare_explicit(&choices, &token).unwrap_err(),
            SkillError::NotFound
        );
        assert_eq!(
            session.read_main(&id, &token).unwrap_err(),
            SkillError::ExplicitOnly
        );
        let prepared = session.prepare_explicit(&choices[..1], &token).unwrap();
        assert_eq!(
            session.read_main(&id, &token).unwrap_err(),
            SkillError::ExplicitOnly
        );
        session.accept_explicit(&prepared).unwrap();
        assert!(session.read_main(&id, &token).is_ok());
        assert_eq!(
            session.fork().read_main(&id, &token).unwrap_err(),
            SkillError::ExplicitOnly
        );
        session.clear_turn_authorization();
        assert_eq!(
            session.read_main(&id, &token).unwrap_err(),
            SkillError::ExplicitOnly
        );
        assert_eq!(
            session.accept_explicit(&prepared).unwrap_err(),
            SkillError::SelectionChanged
        );
    }
    #[test]
    fn refresh_rejects_stale_metadata_without_rebinding_and_reads_new_body() {
        let f = Fixture::new();
        let id = f.skill("one", "one", true);
        let session = f.session();
        let token = TurnCancellation::new();
        let selections = session.resolve_mentions("$one").unwrap();
        fs::write(
            &id,
            "---\nname: one\ndescription: method one\n---\nVersion two",
        )
        .unwrap();
        assert!(
            session
                .read_main(&id, &token)
                .unwrap()
                .content
                .contains("Version two")
        );
        fs::write(
            &id,
            "---\nname: replacement\ndescription: different\n---\nBody",
        )
        .unwrap();
        session.install_catalog(session.discover(&token).unwrap());
        assert_eq!(
            session.prepare_explicit(&selections, &token).unwrap_err(),
            SkillError::SelectionChanged
        );
    }
    #[test]
    fn manifest_distinguishes_deleted_from_incomplete_and_checks_current_explicit() {
        let f = Fixture::new();
        let id = f.skill("one", "one", false);
        let session = f.session();
        let token = TurnCancellation::new();
        let selected = session.resolve_mentions("$one").unwrap();
        let prepared = session.prepare_explicit(&selected, &token).unwrap();
        let mut manifest = SkillUsageManifest::default();
        manifest.record(prepared.contexts[0].usage.clone());
        let available = session.revalidate_manifest(&manifest, &token).unwrap();
        assert_eq!(available.items[0].status, SkillUsageStatus::Available);
        fs::remove_dir_all(f.0.join("one")).unwrap();
        fs::remove_dir(&f.0).unwrap();
        session.install_catalog(session.discover(&token).unwrap());
        let unresolved = session.revalidate_manifest(&manifest, &token).unwrap();
        assert_eq!(unresolved.items[0].status, SkillUsageStatus::Unverified);
        fs::create_dir_all(&f.0).unwrap();
        session.install_catalog(session.discover(&token).unwrap());
        assert!(
            session
                .revalidate_manifest(&manifest, &token)
                .unwrap()
                .items
                .is_empty()
        );
        // Existing explicit requirements cannot be silently removed by refresh.
        f.skill("one", "one", false);
        session.install_catalog(session.discover(&token).unwrap());
        session.accept_explicit(&prepared).unwrap();
        session.set_enabled(id, false);
        assert_eq!(
            session.revalidate_manifest(&manifest, &token).unwrap_err(),
            SkillError::Disabled
        );
    }
    #[test]
    fn discovery_is_not_published_and_pending_policy_refresh_survives_install() {
        let f = Fixture::new();
        let id = f.skill("one", "one", true);
        let session = f.session();
        let token = TurnCancellation::new();
        let catalog = session.discover(&token).unwrap();
        session.set_enabled(id.clone(), false);
        session.install_catalog(catalog);
        assert!(session.take_refresh_request());
        assert_eq!(
            session.read_main(&id, &token).unwrap_err(),
            SkillError::Disabled
        );
        assert!(
            serde_json::from_str::<serde_json::Value>(&session.render_catalog().unwrap()).unwrap()
                ["skills"]
                .as_array()
                .unwrap()
                .is_empty()
        );
    }
}
