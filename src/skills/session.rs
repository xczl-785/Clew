use super::*;
use crate::TurnCancellation;
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, RwLock,
        atomic::{AtomicU64, Ordering},
    },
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

    /// Opaque reference for local UI drafts. This identifies the selected
    /// package snapshot without making its filesystem path a UI input.
    pub fn reference_id(&self) -> String {
        let mut hash = ring::digest::Context::new(&ring::digest::SHA256);
        for part in [
            self.id.as_os_str().as_encoded_bytes(),
            self.name.as_bytes(),
            self.description.as_bytes(),
            &[u8::from(self.allow_implicit_invocation)],
        ] {
            hash.update(&(part.len() as u64).to_be_bytes());
            hash.update(part);
        }
        hash.finish()
            .as_ref()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect()
    }
}

#[derive(Debug, Clone)]
pub struct PreparedSkills {
    pub contexts: Vec<SkillContext>,
    pub selections: Vec<SkillSelection>,
    generation: u64,
}

#[derive(Clone)]
pub struct SkillsSession {
    state: Arc<RwLock<State>>,
    disabled_source: Option<Arc<dyn Fn() -> Option<Vec<PathBuf>> + Send + Sync>>,
    refresh_gate: Arc<tokio::sync::Mutex<()>>,
    watcher: Arc<Mutex<WatchState>>,
}

#[derive(Default)]
struct WatchState {
    attempted: bool,
    watcher: Option<super::watch::SkillWatcher>,
}

impl std::fmt::Debug for SkillsSession {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SkillsSession")
            .field("state", &self.state)
            .finish_non_exhaustive()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SkillRefreshOutcome {
    Installed,
    Unchanged,
    Incomplete,
    Superseded,
    Deferred,
}

#[derive(Debug, Clone)]
struct State {
    roots: Vec<SkillRoot>,
    disabled: Vec<PathBuf>,
    limits: SkillLimits,
    catalog: Option<SkillCatalog>,
    last_complete_catalog: Option<SkillCatalog>,
    instance: u64,
    revision: u64,
    catalog_revision: u64,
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
            disabled_source: None,
            refresh_gate: Arc::new(tokio::sync::Mutex::new(())),
            watcher: Arc::new(Mutex::new(WatchState::default())),
            state: Arc::new(RwLock::new(State {
                roots,
                disabled,
                limits,
                catalog: None,
                last_complete_catalog: None,
                instance: next_instance(),
                revision: 0,
                catalog_revision: 0,
                authorization: Vec::new(),
                generation: 0,
                refresh_requested: true,
            })),
        })
    }
    /// Application sessions follow saved choices across windows. An unreadable
    /// source retains the last policy rather than implicitly enabling every Skill.
    pub fn with_disabled_source(
        mut self,
        source: impl Fn() -> Option<Vec<PathBuf>> + Send + Sync + 'static,
    ) -> Self {
        self.disabled_source = Some(Arc::new(source));
        self
    }

    pub fn discover(&self, cancellation: &TurnCancellation) -> Result<SkillCatalog, SkillError> {
        let state = self.state.read().expect("skills state poisoned").clone();
        let disabled = self.disabled_source.as_ref().and_then(|read| read());
        let mut catalog = SkillCatalog::discover(
            &state.roots,
            disabled.as_deref().unwrap_or(&state.disabled),
            state.limits,
            cancellation,
        )?;
        catalog.observed_disabled = disabled;
        catalog.discovery_stamp = Some((state.instance, state.revision));
        Ok(catalog)
    }
    /// Only the owner of the accepted worker result commits discovery.
    pub fn install_catalog(&self, catalog: SkillCatalog) {
        self.install(catalog);
    }
    fn install(&self, mut catalog: SkillCatalog) -> SkillRefreshOutcome {
        let mut state = self.state.write().expect("skills state poisoned");
        if catalog.discovery_stamp != Some((state.instance, state.revision)) {
            return SkillRefreshOutcome::Superseded;
        }
        let before = render_catalog_view(&state).ok();
        if let Some(disabled) = catalog.observed_disabled.take() {
            state.disabled = disabled;
        }
        let complete = catalog.is_complete();
        if complete {
            state.last_complete_catalog = Some(catalog.clone());
        }
        state.catalog = Some(catalog);
        state.catalog_revision = state.catalog_revision.wrapping_add(1);
        state.refresh_requested = !complete;
        let outcome = if !complete {
            SkillRefreshOutcome::Incomplete
        } else if render_catalog_view(&state).ok() == before {
            SkillRefreshOutcome::Unchanged
        } else {
            SkillRefreshOutcome::Installed
        };
        let roots = complete.then(|| watch_roots(&state));
        drop(state);
        if let Some(roots) = roots {
            let mut watcher = self.watcher.lock().expect("skills watcher poisoned");
            if let Some(watcher) = watcher.watcher.as_mut() {
                if let Err(error) = watcher.sync_roots(&roots) {
                    tracing::warn!(%error, "skills monitoring roots could not be synchronized");
                }
            }
        }
        outcome
    }
    pub fn catalog(&self) -> Option<SkillCatalog> {
        self.state
            .read()
            .expect("skills state poisoned")
            .catalog
            .clone()
    }
    /// Last complete discovery for presentation; current disables apply even
    /// while a newer scan is pending or incomplete. This is not read authority.
    pub fn display_catalog(&self) -> Option<SkillCatalog> {
        let state = self.state.read().expect("skills state poisoned");
        state
            .last_complete_catalog
            .as_ref()
            .map(|catalog| catalog.display_filtered(&state.disabled))
    }
    pub fn request_refresh(&self) {
        invalidate(&mut self.state.write().expect("skills state poisoned"));
    }
    pub fn needs_refresh(&self) -> bool {
        self.state
            .read()
            .expect("skills state poisoned")
            .refresh_requested
    }
    pub fn roots(&self) -> Vec<SkillRoot> {
        self.state
            .read()
            .expect("skills state poisoned")
            .roots
            .clone()
    }
    pub fn discovery_revision(&self) -> u64 {
        self.state.read().expect("skills state poisoned").revision
    }
    pub fn catalog_revision(&self) -> u64 {
        self.state
            .read()
            .expect("skills state poisoned")
            .catalog_revision
    }
    /// Monitoring is an application opt-in; failure never invalidates a complete scan.
    pub fn start_watching(&self) -> Result<(), SkillError> {
        let roots = watch_roots(&self.state.read().expect("skills state poisoned"));
        let mut state = self.watcher.lock().expect("skills watcher poisoned");
        if state.attempted {
            return Ok(());
        }
        state.attempted = true;
        match super::watch::SkillWatcher::new(roots, self.weak_invalidator()) {
            Ok(watcher) => {
                state.watcher = Some(watcher);
                Ok(())
            }
            Err(error) => {
                tracing::warn!(%error, "skills monitoring unavailable; boundary and manual refresh remain available");
                Err(SkillError::ExecutionUnavailable)
            }
        }
    }
    pub fn weak_invalidator(&self) -> Arc<dyn Fn() + Send + Sync> {
        let state = Arc::downgrade(&self.state);
        Arc::new(move || {
            if let Some(state) = state.upgrade() {
                invalidate(&mut state.write().expect("skills state poisoned"));
            }
        })
    }
    /// One supervised discovery at a time, including workers whose cancelled
    /// caller has stopped waiting. Only the receiving owner installs a result.
    pub async fn refresh(
        &self,
        runtime: &crate::ToolExecutionRuntime,
        owner: &str,
        cancellation: &TurnCancellation,
        force: bool,
    ) -> Result<SkillRefreshOutcome, SkillError> {
        if force {
            self.request_refresh();
        }
        if cancellation.is_cancelled() {
            return Err(SkillError::Cancelled);
        }
        if runtime.has_exclusive_work_for(owner) {
            return Ok(SkillRefreshOutcome::Deferred);
        }
        let guard = tokio::select! {
            biased;
            () = cancellation.cancelled() => return Err(SkillError::Cancelled),
            guard = self.refresh_gate.clone().lock_owned() => guard,
        };
        if cancellation.is_cancelled() {
            return Err(SkillError::Cancelled);
        }
        if runtime.has_exclusive_work_for(owner) {
            return Ok(SkillRefreshOutcome::Deferred);
        }
        if !self.needs_refresh() {
            return Ok(SkillRefreshOutcome::Unchanged);
        }
        let session = self.clone();
        let result = runtime
            .run_host_job(owner, cancellation, move |token| {
                let catalog = session.discover(token);
                (guard, catalog)
            })
            .await;
        let (_guard, catalog) = match result {
            Ok(result) => result,
            Err(_) if cancellation.is_cancelled() => return Err(SkillError::Cancelled),
            Err(error) => {
                // Admission is an authoritative result. The execution domain can
                // change again before this owner observes it, so a later runtime
                // snapshot cannot determine why this particular job was refused.
                let deferred = serde_json::from_str::<serde_json::Value>(error.content())
                    .ok()
                    .is_some_and(|value| {
                        matches!(
                            value["error"]["code"].as_str(),
                            Some("ToolExecutionCapacityExceeded" | "ToolExecutionConflict")
                        )
                    });
                return if deferred {
                    Ok(SkillRefreshOutcome::Deferred)
                } else {
                    Err(SkillError::ExecutionUnavailable)
                };
            }
        };
        if cancellation.is_cancelled() {
            return Err(SkillError::Cancelled);
        }
        Ok(self.install(catalog?))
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
        invalidate(&mut state);
    }
    /// Child sessions discover independently and never inherit explicit permission.
    pub fn fork(&self) -> Self {
        let mut state = self.state.read().expect("skills state poisoned").clone();
        state.authorization.clear();
        state.instance = next_instance();
        state.revision = 0;
        state.refresh_requested = true;
        Self {
            state: Arc::new(RwLock::new(state)),
            disabled_source: self.disabled_source.clone(),
            refresh_gate: Arc::new(tokio::sync::Mutex::new(())),
            watcher: Arc::new(Mutex::new(WatchState::default())),
        }
    }
    pub fn clear_turn_authorization(&self) {
        let mut state = self.state.write().expect("skills state poisoned");
        state.authorization.clear();
        state.generation = state.generation.wrapping_add(1);
    }
    pub fn render_catalog(&self) -> Result<String, SkillError> {
        let state = self.state.read().expect("skills state poisoned");
        render_catalog_view(&state)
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

fn next_instance() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

fn invalidate(state: &mut State) {
    state.revision = state.revision.wrapping_add(1);
    state.refresh_requested = true;
}

fn watch_roots(state: &State) -> Vec<PathBuf> {
    let mut roots: Vec<_> = state.roots.iter().map(|root| root.path.clone()).collect();
    roots.extend(
        state
            .roots
            .iter()
            .filter(|root| root.source == super::SkillSource::Plugin)
            .filter_map(|root| {
                roots::external_pool(&root.path)
                    .map(|application| application.join("config.json"))
                    .or_else(|| crate::plugins::skill_config(&root.path))
            }),
    );
    if let Some(catalog) = &state.last_complete_catalog {
        roots.extend(
            catalog
                .entries()
                .iter()
                .map(|entry| entry.package.root().to_owned()),
        );
    }
    roots.sort();
    roots.dedup();
    roots
}

fn render_catalog_view(state: &State) -> Result<String, SkillError> {
    let complete = state
        .catalog
        .as_ref()
        .is_some_and(SkillCatalog::is_complete);
    let status = if complete {
        "ready"
    } else if state.last_complete_catalog.is_some() {
        "unverified"
    } else {
        "unavailable"
    };
    let mut entries: Vec<_> = state
        .last_complete_catalog
        .as_ref()
        .into_iter()
        .flat_map(|catalog| catalog.entries())
        .filter(|entry| {
            entry.enabled
                && !state
                    .disabled
                    .iter()
                    .any(|path| path == entry.package.id().path())
                && entry.package.allows_implicit_invocation()
        })
        .collect();
    entries.sort_by(|left, right| {
        left.package
            .id()
            .cmp(right.package.id())
            .then_with(|| left.package.name().cmp(right.package.name()))
    });
    let descriptions: Vec<_> = entries
        .iter()
        .map(|entry| entry.package.description())
        .collect();
    let mut skills: Vec<_> = entries.iter().map(|entry| serde_json::json!({
        "id":entry.package.id().path(), "name":entry.package.name(), "description":"",
        "source":format!("{:?}",entry.source), "allow_implicit_invocation":entry.package.allows_implicit_invocation(),
    })).collect();
    let total = skills.len();
    let encode = |skills: &[serde_json::Value]| {
        serde_json::json!({"complete":complete, "status":status, "skills":skills, "omitted":total-skills.len()}).to_string()
    };
    // Admit identities first. Description truncation and omitted identities are
    // display limits, independent of whether source discovery was complete.
    while encode(&skills).len() > state.limits.max_catalog_bytes {
        if skills.pop().is_none() {
            return Err(SkillError::FileTooLarge);
        }
    }
    for index in 0..skills.len() {
        let remaining = state.limits.max_catalog_bytes - encode(&skills).len();
        let allowance = remaining / (skills.len() - index);
        let chars: Vec<_> = descriptions[index].chars().collect();
        let mut low = 0;
        let mut high = chars.len();
        while low < high {
            let mid = low + (high - low).div_ceil(2);
            let text: String = chars[..mid].iter().collect();
            let bytes = serde_json::to_string(&text)
                .expect("serializable description")
                .len()
                - 2;
            if bytes <= allowance {
                low = mid;
            } else {
                high = mid - 1;
            }
        }
        skills[index]["description"] = chars[..low].iter().collect::<String>().into();
    }
    Ok(encode(&skills))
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
        return catalog::check_access(entry, SkillAccess::Explicit);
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
    fn external_skill_follows_approved_snapshot_independently_of_mcp() {
        use crate::external_plugin_package::{PackageOrigin, read_installed};

        let fixture = Fixture::new();
        let base = fixture.0.canonicalize().unwrap();
        let app = base.join("app");
        let cancel = TurnCancellation::new();
        let pool = app.join("plugins/external");
        let config = app.join("config.json");
        // The real root derivation serves both Desktop and TUI. Its managed
        // boundary already exists in the session before installing any package.
        let repo = crate::RepositoryBinding::new(&base).unwrap();
        let app_root = crate::local_data_root::LocalDataRoot::new(&app);
        let roots = super::discover_roots(&repo, &base, &base, &app_root, &[]).unwrap();
        let managed: Vec<_> = roots.into_iter().filter(|root| root.path == pool).collect();
        assert_eq!(managed.len(), 1);
        assert_eq!(managed[0].source, SkillSource::Plugin);
        let session = SkillsSession::new(managed, vec![], SkillLimits::default()).unwrap();
        assert!(watch_roots(&session.state.read().unwrap()).contains(&config));
        session.install_catalog(session.discover(&cancel).unwrap());
        assert!(session.catalog().unwrap().entries().is_empty());

        let staging = base.join("approved-snapshot");
        let skill = "m4-fixture";
        let main_rel = format!("skills/{skill}/SKILL.md");
        let resource_rel = format!("skills/{skill}/references/notes.md");
        fs::create_dir_all(staging.join(&resource_rel).parent().unwrap()).unwrap();
        fs::write(
            staging.join("plugin.json"),
            r#"{"$schema":"https://agent-plugins.org/schemas/1.0.0/plugin.schema.json","name":"fixture-plugin"}"#,
        )
        .unwrap();
        let original = "---
name: m4-fixture
description: A test method
---
Approved content";
        fs::write(staging.join(&main_rel), original).unwrap();
        fs::write(staging.join(&resource_rel), "Approved notes").unwrap();
        let origin = PackageOrigin::Local {
            path: staging.clone(),
        };
        let package = read_installed(&staging, origin).unwrap();
        let destination = pool.join("fixture-plugin").join(&package.digest);
        fs::create_dir_all(destination.parent().unwrap()).unwrap();
        fs::rename(&staging, &destination).unwrap();
        // Merely placing a valid snapshot in the managed directory has no effect.
        session.request_refresh();
        session.install_catalog(session.discover(&cancel).unwrap());
        assert!(session.catalog().unwrap().entries().is_empty());

        let write_intent = |enabled| {
            let value = serde_json::json!({"plugins":{"external":{"fixture-plugin":{
                "origin":{"kind":"local","path":fixture.0},
                "digest":package.digest,"enabled":enabled,"materialized":true
            }}}});
            fs::write(&config, value.to_string()).unwrap();
        };
        write_intent(true);
        session.request_refresh();
        session.install_catalog(session.discover(&cancel).unwrap());
        let catalog = session.catalog().unwrap();
        assert_eq!(catalog.entries().len(), 1);
        let entry = &catalog.entries()[0];
        let id = entry.package.id().path().to_owned();
        assert_eq!(entry.source, SkillSource::Plugin);
        assert!(!entry.package.allows_implicit_invocation());
        assert!(!session.render_catalog().unwrap().contains("m4-fixture"));
        assert_eq!(
            session.read_main(&id, &cancel).unwrap_err(),
            SkillError::ExplicitOnly
        );

        // Mixed casing never converts a managed Skill into an ordinary
        // implicit Skill, including where the OS treats it as the same path.
        let alias = app
            .join("PLUGINS/EXTERNAL/FIXTURE-PLUGIN")
            .join(package.digest.to_ascii_uppercase())
            .join(&main_rel);
        assert_eq!(
            super::package::read_package(&alias, &SkillLimits::default()).unwrap_err(),
            SkillError::SelectionChanged
        );

        // Only the explicitly selected Turn receives content; resources follow
        // the same trust decision and are not loaded by this discovery.
        let selection = session.resolve_mentions("$m4-fixture").unwrap();
        let prepared = session.prepare_explicit(&selection, &cancel).unwrap();
        session.accept_explicit(&prepared).unwrap();
        assert!(
            session
                .read_main(&id, &cancel)
                .unwrap()
                .content
                .contains("Approved content")
        );
        let relative = Path::new("references/notes.md");
        assert_eq!(
            session
                .read_resource(&id, relative, 1, 1, &cancel)
                .unwrap()
                .content(),
            "Approved notes"
        );

        // Unretained files do not contribute to the accepted digest, and must
        // not become readable merely by appearing in the installed directory.
        let ignored = destination.join(format!("skills/{skill}/references/unapproved.py"));
        fs::write(&ignored, "Never part of the approved package").unwrap();
        assert_eq!(
            session
                .read_resource(&id, Path::new("references/unapproved.py"), 1, 1, &cancel)
                .unwrap_err(),
            SkillError::NotFound
        );
        let host_config = destination.join(format!("skills/{skill}/agents/openai.yaml"));
        fs::create_dir_all(host_config.parent().unwrap()).unwrap();
        fs::write(&host_config, "interface: {display_name: Unapproved}").unwrap();
        assert_eq!(
            super::package::read_package(&id, &SkillLimits::default())
                .unwrap()
                .package()
                .display_name(),
            skill
        );

        // Fail closed without waiting for the asynchronously coalesced watcher.
        let notes = destination.join(&resource_rel);
        fs::write(&notes, "Unapproved notes").unwrap();
        assert_eq!(
            session
                .read_resource(&id, relative, 1, 1, &cancel)
                .unwrap_err(),
            SkillError::SelectionChanged
        );
        assert_eq!(
            session.validate_selections(&selection),
            Err(SkillError::SelectionChanged)
        );
        fs::write(&notes, "Approved notes").unwrap();
        write_intent(false);
        assert_eq!(
            session.read_main(&id, &cancel).unwrap_err(),
            SkillError::SelectionChanged
        );
        assert_eq!(
            session.validate_selections(&selection),
            Err(SkillError::SelectionChanged)
        );
        session.request_refresh();
        session.install_catalog(session.discover(&cancel).unwrap());
        assert!(session.catalog().unwrap().entries().is_empty());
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

    #[test]
    fn refresh_revision_rejects_stale_catalog_without_consuming_dirty_request() {
        let f = Fixture::new();
        f.skill("one", "one", true);
        let session = f.session();
        let token = TurnCancellation::new();
        let stale = session.discover(&token).unwrap();
        session.request_refresh();
        fs::remove_dir_all(f.0.join("one")).unwrap();
        session.install_catalog(session.discover(&token).unwrap());
        session.install_catalog(stale);
        assert!(session.catalog().unwrap().entries().is_empty());
        assert!(!session.needs_refresh());
    }

    #[test]
    fn incomplete_scan_preserves_last_complete_model_view_and_current_disable() {
        let f = Fixture::new();
        let id = f.skill("one", "one", true);
        let session = f.session();
        fs::remove_dir_all(&f.0).unwrap();
        session.request_refresh();
        session.install_catalog(session.discover(&TurnCancellation::new()).unwrap());
        let view: serde_json::Value =
            serde_json::from_str(&session.render_catalog().unwrap()).unwrap();
        assert_eq!(view["status"], "unverified");
        assert_eq!(view["complete"], false);
        assert_eq!(view["skills"].as_array().unwrap().len(), 1);
        session.set_enabled(id, false);
        let view: serde_json::Value =
            serde_json::from_str(&session.render_catalog().unwrap()).unwrap();
        assert!(view["skills"].as_array().unwrap().is_empty());
        assert!(session.needs_refresh());
    }

    #[test]
    fn no_complete_view_is_unavailable_rather_than_empty_complete() {
        let session = SkillsSession::new(vec![], vec![], SkillLimits::default()).unwrap();
        let view: serde_json::Value =
            serde_json::from_str(&session.render_catalog().unwrap()).unwrap();
        assert_eq!(view["status"], "unavailable");
        assert_eq!(view["complete"], false);
        assert_eq!(view["omitted"], 0);
    }

    #[test]
    fn catalog_budget_keeps_identity_before_description_and_marks_omission_separately() {
        let f = Fixture::new();
        f.skill("one", "one", true);
        fs::write(
            f.0.join("one/SKILL.md"),
            format!(
                "---\nname: one\ndescription: {}\n---\nbody",
                "文🙂".repeat(1000)
            ),
        )
        .unwrap();
        let session = SkillsSession::new(
            vec![SkillRoot {
                path: f.0.clone(),
                source: SkillSource::Extra,
            }],
            vec![],
            SkillLimits {
                max_catalog_bytes: 512,
                ..Default::default()
            },
        )
        .unwrap();
        session.install_catalog(session.discover(&TurnCancellation::new()).unwrap());
        let text = session.render_catalog().unwrap();
        assert!(text.len() <= 512);
        let view: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(view["complete"], true);
        assert_eq!(view["skills"][0]["name"], "one");
        assert!(view["skills"][0]["id"].is_string());
        assert_eq!(view["omitted"], 0);
    }

    #[tokio::test]
    async fn refresh_unchanged_coalesces_and_force_scans_again() {
        let f = Fixture::new();
        f.skill("one", "one", true);
        let session = f.session();
        let runtime = crate::ToolExecutionRuntime::new(1);
        let token = TurnCancellation::new();
        let accepted = session.catalog_revision();
        assert_eq!(
            session
                .refresh(&runtime, "test", &token, false)
                .await
                .unwrap(),
            SkillRefreshOutcome::Unchanged
        );
        assert_eq!(runtime.snapshot().completed, 0);
        assert_eq!(session.catalog_revision(), accepted);
        assert_eq!(
            session
                .refresh(&runtime, "test", &token, true)
                .await
                .unwrap(),
            SkillRefreshOutcome::Unchanged
        );
        assert_eq!(session.catalog_revision(), accepted + 1);
    }

    #[test]
    fn discovery_revision_is_independent_of_turn_authorization_and_session_identity() {
        let f = Fixture::new();
        f.skill("one", "one", true);
        let session = f.session();
        let token = TurnCancellation::new();
        let catalog = session.discover(&token).unwrap();
        session.clear_turn_authorization();
        assert_eq!(session.discovery_revision(), 0);
        assert_ne!(session.install(catalog), SkillRefreshOutcome::Superseded);
        let child = session.fork();
        assert_eq!(
            child.install(session.discover(&token).unwrap()),
            SkillRefreshOutcome::Superseded
        );
        let invalidator = session.weak_invalidator();
        invalidator();
        assert!(session.needs_refresh());
        assert_eq!(session.discovery_revision(), 1);
        assert_eq!(child.discovery_revision(), 0);
        drop(session);
        invalidator(); // Revoked weak callback has no owner to mutate or retain.
    }

    #[tokio::test]
    async fn cancellation_while_waiting_for_refresh_gate_does_not_consume_pending_work() {
        let session = SkillsSession::new(vec![], vec![], SkillLimits::default()).unwrap();
        let guard = session.refresh_gate.clone().lock_owned().await;
        let runtime = crate::ToolExecutionRuntime::new(1);
        let token = TurnCancellation::new();
        let refresh = session.refresh(&runtime, "test", &token, false);
        tokio::pin!(refresh);
        tokio::select! {
            result = &mut refresh => panic!("refresh must wait for gate: {result:?}"),
            () = tokio::task::yield_now() => token.cancel(),
        }
        assert_eq!(refresh.await.unwrap_err(), SkillError::Cancelled);
        assert!(session.needs_refresh());
        assert_eq!(runtime.snapshot().running, 0);
        drop(guard);
        assert_eq!(
            session
                .refresh(&runtime, "test", &TurnCancellation::new(), false)
                .await
                .unwrap(),
            SkillRefreshOutcome::Installed
        );
    }

    #[tokio::test]
    async fn cancelled_host_wait_keeps_refresh_gate_until_worker_exits() {
        let session = SkillsSession::new(vec![], vec![], SkillLimits::default()).unwrap();
        let guard = session.refresh_gate.clone().lock_owned().await;
        let runtime = crate::ToolExecutionRuntime::new(1);
        let worker_runtime = runtime.clone();
        let token = TurnCancellation::new();
        let worker_token = token.clone();
        let (started, start) = tokio::sync::oneshot::channel();
        let (release, finish) = std::sync::mpsc::channel();
        let job = tokio::spawn(async move {
            worker_runtime
                .run_host_job("test", &worker_token, move |_| {
                    started.send(()).unwrap();
                    finish.recv().unwrap();
                    (guard, ())
                })
                .await
        });
        start.await.unwrap();
        token.cancel();
        assert!(job.await.unwrap().is_err());
        assert!(
            session.refresh_gate.try_lock().is_err(),
            "caller cancellation cannot release an active scan's gate"
        );
        release.send(()).unwrap();
        let _guard = tokio::time::timeout(
            std::time::Duration::from_secs(2),
            session.refresh_gate.lock(),
        )
        .await
        .expect("worker exit releases refresh gate");
    }

    #[tokio::test]
    async fn shared_capacity_defers_refresh_without_accepting_and_retries_after_reclamation() {
        let session = SkillsSession::new(vec![], vec![], SkillLimits::default()).unwrap();
        let runtime = crate::ToolExecutionRuntime::new(1);
        let occupied = runtime.clone();
        let (started, start) = tokio::sync::oneshot::channel();
        let (release, finish) = std::sync::mpsc::channel();
        let worker = tokio::spawn(async move {
            occupied
                .run_host_job("other-child", &TurnCancellation::new(), move |_| {
                    started.send(()).unwrap();
                    finish.recv().unwrap();
                })
                .await
        });
        start.await.unwrap();
        assert!(!runtime.has_exclusive_work());
        assert_eq!(
            session
                .refresh(&runtime, "current-child", &TurnCancellation::new(), false)
                .await
                .unwrap(),
            SkillRefreshOutcome::Deferred
        );
        assert!(session.catalog().is_none());
        assert_eq!(session.catalog_revision(), 0);
        assert!(session.needs_refresh());
        release.send(()).unwrap();
        worker.await.unwrap().unwrap();
        assert_eq!(
            session
                .refresh(&runtime, "current-child", &TurnCancellation::new(), false)
                .await
                .unwrap(),
            SkillRefreshOutcome::Installed
        );
        assert!(session.catalog().unwrap().is_complete());
        assert!(!session.needs_refresh());
    }
}
