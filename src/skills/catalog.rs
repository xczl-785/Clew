use super::*;
use crate::TurnCancellation;
use std::{collections::HashSet, fs, io::ErrorKind};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SkillAccess {
    Explicit,
    Implicit,
}

#[derive(Debug, Clone)]
pub struct SkillEntry {
    pub package: SkillPackage,
    pub source: SkillSource,
    pub discovery_path: PathBuf,
    pub enabled: bool,
}

#[derive(Debug, Clone)]
pub struct SkillDiagnostic {
    pub path: PathBuf,
    pub error: SkillError,
}

#[derive(Debug, Clone)]
pub struct SkillCatalog {
    pub(super) discovery_stamp: Option<(u64, u64)>,
    pub(super) observed_disabled: Option<Vec<PathBuf>>,
    entries: Vec<SkillEntry>,
    diagnostics: Vec<SkillDiagnostic>,
    complete: bool,
    diagnostics_truncated: bool,
    limits: SkillLimits,
}

impl SkillCatalog {
    pub fn discover(
        roots: &[SkillRoot],
        disabled: &[PathBuf],
        limits: SkillLimits,
        cancellation: &TurnCancellation,
    ) -> Result<Self, SkillError> {
        limits.validate()?;
        check_cancel(cancellation)?;
        let mut catalog = Self {
            discovery_stamp: None,
            observed_disabled: None,
            entries: Vec::new(),
            diagnostics: Vec::new(),
            complete: true,
            diagnostics_truncated: false,
            limits,
        };
        let disabled: HashSet<_> = disabled
            .iter()
            .map(|path| fs::canonicalize(path).unwrap_or_else(|_| path.clone()))
            .collect();
        let mut seen_roots = HashSet::new();
        let mut seen_packages = HashSet::new();
        for root in roots {
            check_cancel(cancellation)?;
            if !root.path.is_absolute() {
                catalog.problem(&root.path, SkillError::UnsupportedPath, true);
                continue;
            }
            if root.source == SkillSource::Plugin {
                if let Some(application) = roots::external_pool(&root.path) {
                    let application = crate::local_data_root::LocalDataRoot::new(application);
                    for path in crate::plugins::external_skill_roots(&application) {
                        check_cancel(cancellation)?;
                        catalog.record_package(
                            &path.join("SKILL.md"),
                            SkillSource::Plugin,
                            &disabled,
                            &mut seen_packages,
                        );
                    }
                    continue;
                }
                if !crate::plugins::skill_enabled(&root.path) {
                    continue;
                }
            }
            if root.source == SkillSource::System {
                if let Err(error) = super::system::install_at(&root.path) {
                    // A broken managed cache must not hide ordinary local skills.
                    catalog.problem(&root.path, error, false);
                    continue;
                }
            }
            let canonical = match fs::canonicalize(&root.path) {
                Ok(path) => path,
                Err(error)
                    if error.kind() == ErrorKind::NotFound && root.source != SkillSource::Extra =>
                {
                    continue;
                }
                Err(error) => {
                    catalog.problem(&root.path, io_error(error), true);
                    continue;
                }
            };
            if !seen_roots.insert(canonical) {
                continue;
            }
            let mut budget = catalog.limits.max_entries_per_root;
            catalog.scan(
                &root.path,
                root.source,
                0,
                &mut budget,
                &disabled,
                &mut seen_packages,
                cancellation,
            )?;
        }
        check_cancel(cancellation)?;
        Ok(catalog)
    }
    pub fn entries(&self) -> &[SkillEntry] {
        &self.entries
    }
    pub(super) fn display_filtered(&self, disabled: &[PathBuf]) -> Self {
        let mut catalog = self.clone();
        for entry in &mut catalog.entries {
            entry.enabled &= !disabled
                .iter()
                .any(|path| path == entry.package.id().path());
        }
        catalog
    }
    pub fn diagnostics(&self) -> &[SkillDiagnostic] {
        &self.diagnostics
    }
    pub fn is_complete(&self) -> bool {
        self.complete
    }
    pub fn diagnostics_truncated(&self) -> bool {
        self.diagnostics_truncated
    }
    pub fn select_name(&self, name: &str, access: SkillAccess) -> Result<&SkillEntry, SkillError> {
        if !self.complete {
            return Err(SkillError::IncompleteCatalog);
        }
        let named: Vec<_> = self
            .entries
            .iter()
            .filter(|entry| entry.package.name == name)
            .collect();
        let enabled: Vec<_> = named
            .iter()
            .copied()
            .filter(|entry| entry.enabled)
            .collect();
        let entry = match enabled.as_slice() {
            [] if !named.is_empty() => return Err(SkillError::Disabled),
            [] => return Err(SkillError::UnknownSkill),
            [entry] => *entry,
            _ => return Err(SkillError::AmbiguousName),
        };
        check_access(entry, access)?;
        Ok(entry)
    }
    pub fn read_main(
        &self,
        id: &SkillId,
        access: SkillAccess,
        cancellation: &TurnCancellation,
    ) -> Result<SkillDocument, SkillError> {
        check_cancel(cancellation)?;
        let entry = self
            .entries
            .iter()
            .find(|entry| &entry.package.id == id)
            .ok_or(SkillError::UnknownSkill)?;
        check_access(entry, access)?;
        let document = package::read_package(&entry.discovery_path, &self.limits)?;
        check_cancel(cancellation)?;
        if document.package.id != entry.package.id
            || document.package.root != entry.package.root
            || document.package.name != entry.package.name
            || document.package.description != entry.package.description
        {
            return Err(SkillError::SelectionChanged);
        }
        if access == SkillAccess::Implicit && !document.package.allow_implicit_invocation {
            return Err(SkillError::ExplicitOnly);
        }
        Ok(document)
    }
    pub fn select_path(&self, path: &Path, access: SkillAccess) -> Result<&SkillEntry, SkillError> {
        let entry = self
            .entries
            .iter()
            .find(|entry| entry.package.id.path() == path || entry.discovery_path == path)
            .ok_or(if self.complete {
                SkillError::UnknownSkill
            } else {
                SkillError::IncompleteCatalog
            })?;
        check_access(entry, access)?;
        Ok(entry)
    }
    pub fn read_resource(
        &self,
        id: &SkillId,
        access: SkillAccess,
        relative: &Path,
        start: usize,
        end: usize,
        cancellation: &TurnCancellation,
    ) -> Result<SkillResource, SkillError> {
        let current = self.read_main(id, access, cancellation)?;
        let resource =
            package::read_resource(&current.package, relative, start, end, &self.limits)?;
        check_cancel(cancellation)?;
        Ok(resource)
    }
    /// Safe data encoding, not interpolated XML or trusted instructions.
    pub fn render_implicit_catalog(&self) -> Result<String, SkillError> {
        let entries: Vec<_> = self.entries.iter().filter(|entry| entry.enabled && entry.package.allow_implicit_invocation).map(|entry| {
            serde_json::json!({"id":entry.package.id.path(),"name":entry.package.name,"description":entry.package.description})
        }).collect();
        let content = serde_json::json!({"complete": self.complete, "skills":entries}).to_string();
        if content.len() > self.limits.max_catalog_bytes {
            return Err(SkillError::FileTooLarge);
        }
        Ok(content)
    }
    fn problem(&mut self, path: &Path, error: SkillError, incomplete: bool) {
        self.complete &= !incomplete;
        if self.diagnostics.len() < self.limits.max_diagnostics {
            self.diagnostics.push(SkillDiagnostic {
                path: path.to_path_buf(),
                error,
            });
        } else {
            self.diagnostics_truncated = true;
        }
    }
    fn record_package(
        &mut self,
        main: &Path,
        source: SkillSource,
        disabled: &HashSet<PathBuf>,
        seen: &mut HashSet<SkillId>,
    ) {
        match package::read_package(main, &self.limits) {
            Ok(document) if !seen.contains(&document.package.id) => {
                if self.entries.len() == self.limits.max_candidates {
                    self.problem(
                        main.parent().unwrap_or(main),
                        SkillError::IncompleteCatalog,
                        true,
                    );
                    return;
                }
                let enabled =
                    !disabled.contains(document.package.id.path()) && !disabled.contains(main);
                let source =
                    if crate::plugins::external_skill_identity(&document.package.root).is_some() {
                        SkillSource::Plugin // aliases cannot turn a managed Skill into an unmanaged one
                    } else {
                        source
                    };
                seen.insert(document.package.id.clone());
                self.entries.push(SkillEntry {
                    package: document.package,
                    source,
                    discovery_path: main.to_owned(),
                    enabled,
                });
            }
            Ok(_) => {}
            Err(error) => self.problem(
                main,
                error,
                matches!(error, SkillError::Io(_) | SkillError::NotFound),
            ),
        }
    }
    #[allow(clippy::too_many_arguments)]
    fn scan(
        &mut self,
        directory: &Path,
        source: SkillSource,
        depth: usize,
        budget: &mut usize,
        disabled: &HashSet<PathBuf>,
        seen: &mut HashSet<SkillId>,
        cancellation: &TurnCancellation,
    ) -> Result<(), SkillError> {
        check_cancel(cancellation)?;
        let main = directory.join("SKILL.md");
        if main.to_str().is_none() {
            self.problem(&main, SkillError::UnsupportedPath, true);
            return Ok(());
        }
        match fs::symlink_metadata(&main) {
            Ok(_) => {
                self.record_package(&main, source, disabled, seen);
                return check_cancel(cancellation);
            }
            Err(error) if error.kind() == ErrorKind::NotFound => {}
            Err(error) => {
                self.problem(&main, io_error(error), true);
                return Ok(());
            }
        }
        let read_dir = match fs::read_dir(directory) {
            Ok(entries) => entries,
            Err(error) => {
                self.problem(directory, io_error(error), true);
                return Ok(());
            }
        };
        let mut entries = Vec::new();
        for entry in read_dir {
            check_cancel(cancellation)?;
            if *budget == 0 {
                self.problem(directory, SkillError::IncompleteCatalog, true);
                break;
            }
            *budget -= 1;
            match entry {
                Ok(entry) => entries.push(entry),
                Err(error) => self.problem(directory, io_error(error), true),
            }
        }
        entries.sort_by_key(|entry| entry.file_name());
        for entry in entries {
            check_cancel(cancellation)?;
            if entry.file_name() == ".git"
                || entry.file_name() == "node_modules"
                || (source == SkillSource::Application
                    && depth == 0
                    && entry.file_name() == ".system")
                || (source == SkillSource::Application
                    && depth == 0
                    && entry.file_name() == ".clew-system-skills-staging")
            {
                continue;
            }
            let kind = match entry.file_type() {
                Ok(kind) => kind,
                Err(error) => {
                    self.problem(&entry.path(), io_error(error), true);
                    continue;
                }
            };
            if !kind.is_dir() && !kind.is_symlink() {
                continue;
            }
            if depth >= self.limits.max_depth {
                self.problem(&entry.path(), SkillError::IncompleteCatalog, true);
                continue;
            }
            if kind.is_symlink() && !entry.path().join("SKILL.md").exists() {
                // Only package directory links are followed, never arbitrary linked trees.
                self.problem(&entry.path(), SkillError::UnsupportedPath, true);
                continue;
            }
            self.scan(
                &entry.path(),
                source,
                depth + 1,
                budget,
                disabled,
                seen,
                cancellation,
            )?;
        }
        Ok(())
    }
}

fn check_cancel(cancellation: &TurnCancellation) -> Result<(), SkillError> {
    if cancellation.is_cancelled() {
        Err(SkillError::Cancelled)
    } else {
        Ok(())
    }
}
pub(super) fn check_access(entry: &SkillEntry, access: SkillAccess) -> Result<(), SkillError> {
    if !entry.enabled {
        Err(SkillError::Disabled)
    } else if access == SkillAccess::Implicit && !entry.package.allow_implicit_invocation {
        Err(SkillError::ExplicitOnly)
    } else if entry.source == SkillSource::Plugin
        && crate::plugins::skill_identity(&entry.package.root).is_some()
        && !crate::plugins::skill_enabled(&entry.package.root)
    {
        // Like external snapshots, an installed built-in may have been turned
        // off since discovery, before its filesystem notification arrives.
        Err(SkillError::SelectionChanged)
    } else {
        package::ensure_current_external(&entry.package.root)
    }
}
fn io_error(error: std::io::Error) -> SkillError {
    if error.kind() == ErrorKind::NotFound {
        SkillError::NotFound
    } else {
        SkillError::Io(error.kind())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(0);
    struct Fixture(PathBuf);
    impl Fixture {
        fn new() -> Self {
            let path = std::env::temp_dir().join(format!(
                "skills-catalog-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            std::fs::create_dir_all(&path).unwrap();
            Self(path)
        }
        fn skill(&self, directory: &str, name: &str) -> PathBuf {
            let root = self.0.join(directory);
            std::fs::create_dir_all(&root).unwrap();
            let path = root.join("SKILL.md");
            std::fs::write(
                &path,
                format!("---\nname: {name}\ndescription: recovery method\n---\nOriginal"),
            )
            .unwrap();
            path
        }
        fn root(&self) -> SkillRoot {
            SkillRoot {
                path: self.0.clone(),
                source: SkillSource::Extra,
            }
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn same_identity_deduplicates_but_same_name_is_ambiguous() {
        let f = Fixture::new();
        f.skill("a", "recovery");
        f.skill("b", "recovery");
        let catalog = SkillCatalog::discover(
            &[f.root(), f.root()],
            &[],
            SkillLimits::default(),
            &TurnCancellation::new(),
        )
        .unwrap();
        assert_eq!(catalog.entries().len(), 2);
        assert_eq!(
            catalog
                .select_name("recovery", SkillAccess::Explicit)
                .unwrap_err(),
            SkillError::AmbiguousName
        );
    }

    #[test]
    fn incomplete_discovery_cannot_prove_unique_name() {
        let f = Fixture::new();
        f.skill("a", "recovery");
        f.skill("b", "recovery");
        let limits = SkillLimits {
            max_candidates: 1,
            ..Default::default()
        };
        let catalog =
            SkillCatalog::discover(&[f.root()], &[], limits, &TurnCancellation::new()).unwrap();
        assert!(!catalog.is_complete());
        assert_eq!(catalog.entries().len(), 1);
        assert_eq!(
            catalog
                .select_name("recovery", SkillAccess::Explicit)
                .unwrap_err(),
            SkillError::IncompleteCatalog
        );
    }

    #[test]
    fn bad_package_is_isolated_and_policy_blocks_implicit_use() {
        let f = Fixture::new();
        let path = f.skill("good", "recovery");
        f.skill("bad", "broken");
        std::fs::write(f.0.join("bad/SKILL.md"), "not a package").unwrap();
        std::fs::create_dir_all(f.0.join("good/agents")).unwrap();
        std::fs::write(
            f.0.join("good/agents/openai.yaml"),
            "policy:\n  allow_implicit_invocation: false",
        )
        .unwrap();
        let catalog = SkillCatalog::discover(
            &[f.root()],
            &[],
            SkillLimits::default(),
            &TurnCancellation::new(),
        )
        .unwrap();
        assert_eq!(catalog.entries().len(), 1);
        assert_eq!(catalog.diagnostics().len(), 1);
        assert_eq!(
            catalog
                .select_name("recovery", SkillAccess::Implicit)
                .unwrap_err(),
            SkillError::ExplicitOnly
        );
        assert!(
            catalog
                .select_name("recovery", SkillAccess::Explicit)
                .is_ok()
        );
        let disabled = SkillCatalog::discover(
            &[f.root()],
            &[path],
            SkillLimits::default(),
            &TurnCancellation::new(),
        )
        .unwrap();
        assert_eq!(
            disabled
                .select_name("recovery", SkillAccess::Explicit)
                .unwrap_err(),
            SkillError::Disabled
        );
    }

    #[test]
    fn reads_latest_body_and_rejects_deleted_or_changed_identity() {
        let f = Fixture::new();
        let path = f.skill("good", "recovery");
        let catalog = SkillCatalog::discover(
            &[f.root()],
            &[],
            SkillLimits::default(),
            &TurnCancellation::new(),
        )
        .unwrap();
        let id = catalog
            .select_name("recovery", SkillAccess::Explicit)
            .unwrap()
            .package
            .id()
            .clone();
        std::fs::write(
            &path,
            "---\nname: recovery\ndescription: recovery method\n---\nLatest",
        )
        .unwrap();
        let doc = catalog
            .read_main(&id, SkillAccess::Explicit, &TurnCancellation::new())
            .unwrap();
        assert!(doc.content().contains("Latest"));
        std::fs::write(
            &path,
            "---\nname: replaced\ndescription: changed\n---\nLatest",
        )
        .unwrap();
        assert_eq!(
            catalog
                .read_main(&id, SkillAccess::Explicit, &TurnCancellation::new())
                .unwrap_err(),
            SkillError::SelectionChanged
        );
        std::fs::remove_file(&path).unwrap();
        assert_eq!(
            catalog
                .read_main(&id, SkillAccess::Explicit, &TurnCancellation::new())
                .unwrap_err(),
            SkillError::NotFound
        );
    }

    #[test]
    fn cancelled_discovery_and_reads_do_not_succeed() {
        let f = Fixture::new();
        f.skill("good", "recovery");
        let catalog = SkillCatalog::discover(
            &[f.root()],
            &[],
            SkillLimits::default(),
            &TurnCancellation::new(),
        )
        .unwrap();
        let id = catalog.entries()[0].package.id().clone();
        let token = TurnCancellation::new();
        token.cancel();
        assert_eq!(
            SkillCatalog::discover(&[f.root()], &[], SkillLimits::default(), &token).unwrap_err(),
            SkillError::Cancelled
        );
        assert_eq!(
            catalog
                .read_main(&id, SkillAccess::Explicit, &token)
                .unwrap_err(),
            SkillError::Cancelled
        );
    }

    #[test]
    fn explicit_identity_is_still_available_when_catalog_is_incomplete() {
        let f = Fixture::new();
        f.skill("a", "recovery");
        f.skill("b", "recovery");
        let limits = SkillLimits {
            max_candidates: 1,
            ..Default::default()
        };
        let catalog =
            SkillCatalog::discover(&[f.root()], &[], limits, &TurnCancellation::new()).unwrap();
        let entry = &catalog.entries()[0];
        assert!(
            catalog
                .select_path(entry.package.id().path(), SkillAccess::Explicit)
                .is_ok()
        );
        assert!(
            catalog
                .read_main(
                    entry.package.id(),
                    SkillAccess::Explicit,
                    &TurnCancellation::new()
                )
                .is_ok()
        );
    }

    #[test]
    fn current_policy_is_revalidated_before_main_and_resource_reads() {
        let f = Fixture::new();
        f.skill("good", "recovery");
        std::fs::write(f.0.join("good/reference.md"), "reference").unwrap();
        let catalog = SkillCatalog::discover(
            &[f.root()],
            &[],
            SkillLimits::default(),
            &TurnCancellation::new(),
        )
        .unwrap();
        let id = catalog.entries()[0].package.id();
        std::fs::create_dir_all(f.0.join("good/agents")).unwrap();
        std::fs::write(
            f.0.join("good/agents/openai.yaml"),
            "policy:\n  allow_implicit_invocation: false",
        )
        .unwrap();
        assert_eq!(
            catalog
                .read_resource(
                    id,
                    SkillAccess::Implicit,
                    Path::new("reference.md"),
                    1,
                    2,
                    &TurnCancellation::new()
                )
                .unwrap_err(),
            SkillError::ExplicitOnly
        );
        assert_eq!(
            catalog
                .read_resource(
                    id,
                    SkillAccess::Explicit,
                    Path::new("reference.md"),
                    1,
                    2,
                    &TurnCancellation::new()
                )
                .unwrap()
                .content(),
            "reference"
        );
    }

    #[test]
    fn budgets_bound_discovery_diagnostics_and_rendered_catalog() {
        let f = Fixture::new();
        for directory in ["a", "b", "c"] {
            let path = f.skill(directory, directory);
            std::fs::write(path, "invalid").unwrap();
        }
        let catalog = SkillCatalog::discover(
            &[f.root()],
            &[],
            SkillLimits {
                max_diagnostics: 1,
                ..Default::default()
            },
            &TurnCancellation::new(),
        )
        .unwrap();
        assert_eq!(catalog.diagnostics().len(), 1);
        assert!(catalog.diagnostics_truncated());
        let limited = SkillCatalog::discover(
            &[f.root()],
            &[],
            SkillLimits {
                max_entries_per_root: 1,
                ..Default::default()
            },
            &TurnCancellation::new(),
        )
        .unwrap();
        assert!(!limited.is_complete());
        f.skill("a", "good");
        let oversized = SkillCatalog::discover(
            &[f.root()],
            &[],
            SkillLimits {
                max_catalog_bytes: 20,
                ..Default::default()
            },
            &TurnCancellation::new(),
        )
        .unwrap();
        assert_eq!(
            oversized.render_implicit_catalog().unwrap_err(),
            SkillError::FileTooLarge
        );
    }

    #[test]
    fn nested_package_resources_are_not_discovered_as_additional_packages() {
        let f = Fixture::new();
        f.skill("outer", "outer");
        f.skill("outer/references/inner", "inner");
        let catalog = SkillCatalog::discover(
            &[f.root()],
            &[],
            SkillLimits::default(),
            &TurnCancellation::new(),
        )
        .unwrap();
        assert_eq!(catalog.entries().len(), 1);
        assert_eq!(catalog.entries()[0].package.name(), "outer");
    }

    #[test]
    fn rendering_excludes_disabled_and_explicit_only_packages_and_encodes_metadata() {
        let f = Fixture::new();
        f.skill("good", "good");
        let disabled = f.skill("disabled", "disabled");
        f.skill("explicit", "explicit");
        std::fs::create_dir_all(f.0.join("explicit/agents")).unwrap();
        std::fs::write(
            f.0.join("explicit/agents/openai.yaml"),
            "policy:\n  allow_implicit_invocation: false",
        )
        .unwrap();
        let catalog = SkillCatalog::discover(
            &[f.root()],
            &[disabled],
            SkillLimits::default(),
            &TurnCancellation::new(),
        )
        .unwrap();
        let encoded = catalog.render_implicit_catalog().unwrap();
        let value: serde_json::Value = serde_json::from_str(&encoded).unwrap();
        assert_eq!(value["skills"].as_array().unwrap().len(), 1);
        assert_eq!(value["skills"][0]["name"], "good");
    }

    #[test]
    fn missing_optional_defaults_are_empty_but_missing_explicit_root_is_diagnosed() {
        let f = Fixture::new();
        let root = SkillRoot {
            path: f.0.join("missing"),
            source: SkillSource::User,
        };
        let optional = SkillCatalog::discover(
            std::slice::from_ref(&root),
            &[],
            SkillLimits::default(),
            &TurnCancellation::new(),
        )
        .unwrap();
        assert!(optional.is_complete());
        assert!(optional.diagnostics().is_empty());
        let explicit = SkillCatalog::discover(
            &[SkillRoot {
                source: SkillSource::Extra,
                ..root
            }],
            &[],
            SkillLimits::default(),
            &TurnCancellation::new(),
        )
        .unwrap();
        assert!(!explicit.is_complete());
        assert_eq!(explicit.diagnostics()[0].error, SkillError::NotFound);
    }
}
