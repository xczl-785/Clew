//! Bundled method packages. Only the marked cache belongs to the application;
//! user and repository packages remain author-owned. No network or model calls.
use super::SkillError;
use crate::local_data_root::LocalDataRoot;
use ring::digest::{Context, SHA256};
use std::{
    fs, io,
    path::{Path, PathBuf},
};

const OWNER: &str = "clew-system-skills-v1\n";
const MARKER: &str = ".clew-system-skills.marker";
const FILES: &[(&str, &[u8])] = &[
    (
        "clew-docs/SKILL.md",
        include_bytes!("../../assets/system-skills/clew-docs/SKILL.md"),
    ),
    (
        "clew-docs/references/overview.md",
        include_bytes!("../../assets/system-skills/clew-docs/references/overview.md"),
    ),
    (
        "clew-docs/references/conversations.md",
        include_bytes!("../../assets/system-skills/clew-docs/references/conversations.md"),
    ),
    (
        "clew-docs/references/customization.md",
        include_bytes!("../../assets/system-skills/clew-docs/references/customization.md"),
    ),
    (
        "clew-docs/references/troubleshooting.md",
        include_bytes!("../../assets/system-skills/clew-docs/references/troubleshooting.md"),
    ),
];

pub fn system_cache_root(application: &LocalDataRoot) -> PathBuf {
    application.skills_dir().join(".system")
}

pub fn install_system_skills(application: &LocalDataRoot) -> Result<(), SkillError> {
    install_at(&system_cache_root(application))
}

pub(super) fn install_at(destination: &Path) -> Result<(), SkillError> {
    if !destination.is_absolute() || destination.file_name().is_none_or(|n| n != ".system") {
        return Err(SkillError::UnsupportedPath);
    }
    let parent = destination.parent().ok_or(SkillError::UnsupportedPath)?;
    directory(parent)?;
    let lock_path = parent.join(".clew-system-skills.lock");
    match fs::symlink_metadata(&lock_path) {
        Ok(meta) if !meta.is_file() || meta.file_type().is_symlink() => {
            return Err(SkillError::SystemCacheConflict);
        }
        Ok(_) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(io_error(error)),
    }
    let lock = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&lock_path)
        .map_err(io_error)?;
    // Short host-I/O critical section shared by CLI and desktop processes.
    // The OS releases this lock on drop or process exit; no stale PID lock files.
    lock.lock().map_err(io_error)?;
    let expected = fingerprint();
    if let Some(marker) = owned_marker(destination)? {
        if marker == expected
            && FILES.iter().all(|(path, bytes)| {
                let path = destination.join(path);
                fs::symlink_metadata(&path)
                    .is_ok_and(|m| m.is_file() && !m.file_type().is_symlink())
                    && fs::read(path).is_ok_and(|current| current == *bytes)
            })
        {
            return Ok(());
        }
    }
    let staging = parent.join(".clew-system-skills-staging");
    if owned_marker(&staging)?.is_some() {
        fs::remove_dir_all(&staging).map_err(io_error)?;
    }
    fs::create_dir(&staging).map_err(io_error)?;
    let result = (|| {
        fs::write(staging.join(MARKER), format!("{OWNER}pending\n")).map_err(io_error)?;
        for (relative, bytes) in FILES {
            let path = staging.join(relative);
            fs::create_dir_all(path.parent().expect("bundled file parent")).map_err(io_error)?;
            fs::write(path, bytes).map_err(io_error)?;
        }
        fs::write(staging.join(MARKER), &expected).map_err(io_error)?;
        // The destination was verified as our cache under the same lock. Build
        // all files before replacing it; never delete a user-owned skills root.
        if owned_marker(destination)?.is_some() {
            fs::remove_dir_all(destination).map_err(io_error)?;
        }
        fs::rename(&staging, destination).map_err(io_error)
    })();
    if result.is_err() {
        // This invocation created staging after the ownership check.
        let _ = fs::remove_dir_all(staging);
    }
    result
}

fn directory(path: &Path) -> Result<(), SkillError> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_dir() && !meta.file_type().is_symlink() => Ok(()),
        Ok(_) => Err(SkillError::SystemCacheConflict),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            fs::create_dir_all(path).map_err(io_error)
        }
        Err(error) => Err(io_error(error)),
    }
}

fn owned_marker(path: &Path) -> Result<Option<String>, SkillError> {
    match fs::symlink_metadata(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(io_error(error)),
        Ok(meta) if !meta.is_dir() || meta.file_type().is_symlink() => {
            return Err(SkillError::SystemCacheConflict);
        }
        Ok(_) => {}
    }
    let marker = path.join(MARKER);
    let meta = fs::symlink_metadata(&marker).map_err(|error| {
        if error.kind() == io::ErrorKind::NotFound {
            SkillError::SystemCacheConflict
        } else {
            io_error(error)
        }
    })?;
    if !meta.is_file() || meta.file_type().is_symlink() || meta.len() > 128 {
        return Err(SkillError::SystemCacheConflict);
    }
    let marker = fs::read_to_string(marker).map_err(io_error)?;
    if !marker.starts_with(OWNER) {
        return Err(SkillError::SystemCacheConflict);
    }
    Ok(Some(marker))
}

fn fingerprint() -> String {
    let mut hash = Context::new(&SHA256);
    for (path, bytes) in FILES {
        hash.update(path.as_bytes());
        hash.update(&[0]);
        hash.update(bytes);
    }
    let digest = hash.finish();
    format!(
        "{OWNER}{}\n",
        digest
            .as_ref()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>()
    )
}

fn io_error(error: io::Error) -> SkillError {
    SkillError::Io(error.kind())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        RepositoryBinding, TurnCancellation,
        skills::{self, SkillAccess, SkillCatalog, SkillLimits, SkillSource},
    };
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(0);
    struct Fixture(PathBuf);
    impl Fixture {
        fn new() -> Self {
            let path = std::env::temp_dir().join(format!(
                "clew-system-skills-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir_all(path.join("repo")).unwrap();
            Self(path)
        }
        fn app(&self) -> LocalDataRoot {
            LocalDataRoot::new(self.0.join("home/.clew"))
        }
        fn catalog(&self, disabled: &[PathBuf]) -> SkillCatalog {
            let repo = RepositoryBinding::new(self.0.join("repo")).unwrap();
            let roots =
                skills::discover_roots(&repo, repo.root(), &self.0.join("home"), &self.app(), &[])
                    .unwrap();
            SkillCatalog::discover(
                &roots,
                disabled,
                SkillLimits::default(),
                &TurnCancellation::new(),
            )
            .unwrap()
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn clean_home_discovers_one_system_package_and_reads_only_on_demand() {
        let f = Fixture::new();
        let catalog = f.catalog(&[]);
        assert!(catalog.is_complete());
        assert!(catalog.diagnostics().is_empty());
        let entry = catalog
            .select_name("clew-docs", SkillAccess::Implicit)
            .unwrap();
        assert_eq!(entry.source, SkillSource::System);
        assert_eq!(catalog.entries().len(), 1);
        let body = "Use the bundled guides to explain Clew as a product.";
        assert!(!catalog.render_implicit_catalog().unwrap().contains(body));
        assert!(
            catalog
                .read_main(
                    entry.package.id(),
                    SkillAccess::Implicit,
                    &TurnCancellation::new()
                )
                .unwrap()
                .content()
                .contains(body)
        );
        assert!(!f.0.join("home/.agents").exists());
    }

    #[test]
    fn repeated_install_is_unchanged_and_missing_files_or_new_bundle_are_repaired() {
        let f = Fixture::new();
        install_system_skills(&f.app()).unwrap();
        let root = system_cache_root(&f.app());
        let file = root.join("clew-docs/SKILL.md");
        let modified = fs::metadata(&file).unwrap().modified().unwrap();
        install_system_skills(&f.app()).unwrap();
        assert_eq!(modified, fs::metadata(&file).unwrap().modified().unwrap());
        fs::remove_file(&file).unwrap();
        install_system_skills(&f.app()).unwrap();
        assert_eq!(fs::read(&file).unwrap(), FILES[0].1);
        let reference = root.join("clew-docs/references/conversations.md");
        fs::remove_file(&reference).unwrap();
        install_system_skills(&f.app()).unwrap();
        for (path, bytes) in FILES {
            assert_eq!(fs::read(root.join(path)).unwrap(), *bytes);
        }
        fs::write(root.join(MARKER), format!("{OWNER}previous-version\n")).unwrap();
        fs::write(root.join("obsolete.txt"), "old managed file").unwrap();
        install_system_skills(&f.app()).unwrap();
        assert!(!root.join("obsolete.txt").exists());
        assert_eq!(
            fs::read_to_string(root.join(MARKER)).unwrap(),
            fingerprint()
        );
    }

    #[test]
    fn duplicate_names_keep_distinct_identity_and_disable_is_per_path() {
        let f = Fixture::new();
        let user = f.0.join("home/.agents/skills/clew-docs");
        fs::create_dir_all(&user).unwrap();
        fs::write(
            user.join("SKILL.md"),
            "---\nname: clew-docs\ndescription: User documentation\n---\nUser body",
        )
        .unwrap();
        let catalog = f.catalog(&[]);
        assert_eq!(catalog.entries().len(), 2);
        assert_eq!(
            catalog
                .select_name("clew-docs", SkillAccess::Explicit)
                .unwrap_err(),
            SkillError::AmbiguousName
        );
        for entry in catalog.entries() {
            assert!(matches!(
                entry.source,
                SkillSource::User | SkillSource::System
            ));
            assert_eq!(
                catalog
                    .select_path(entry.package.id().path(), SkillAccess::Explicit)
                    .unwrap()
                    .source,
                entry.source
            );
        }
        let system = catalog
            .entries()
            .iter()
            .find(|e| e.source == SkillSource::System)
            .unwrap()
            .package
            .id()
            .path()
            .to_owned();
        let disabled = f.catalog(&[system]);
        assert_eq!(
            disabled
                .select_name("clew-docs", SkillAccess::Explicit)
                .unwrap()
                .source,
            SkillSource::User
        );
        assert!(
            fs::read_to_string(user.join("SKILL.md"))
                .unwrap()
                .ends_with("User body")
        );
    }

    #[test]
    fn foreign_cache_is_preserved_and_only_system_source_is_unavailable() {
        let f = Fixture::new();
        let root = system_cache_root(&f.app());
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join("keep.txt"), "not owned").unwrap();
        let user = f.0.join("repo/.agents/skills/local");
        fs::create_dir_all(&user).unwrap();
        fs::write(
            user.join("SKILL.md"),
            "---\nname: local\ndescription: Local\n---\nLocal body",
        )
        .unwrap();
        let catalog = f.catalog(&[]);
        assert!(catalog.is_complete());
        assert_eq!(
            catalog.diagnostics()[0].error,
            SkillError::SystemCacheConflict
        );
        assert!(catalog.select_name("local", SkillAccess::Implicit).is_ok());
        assert!(
            catalog
                .select_name("clew-docs", SkillAccess::Implicit)
                .is_err()
        );
        assert_eq!(
            fs::read_to_string(root.join("keep.txt")).unwrap(),
            "not owned"
        );
    }

    #[test]
    fn concurrent_installers_and_reopen_share_one_complete_cache() {
        let f = Fixture::new();
        std::thread::scope(|s| {
            for _ in 0..4 {
                let app = f.app();
                s.spawn(move || install_system_skills(&app).unwrap());
            }
        });
        let first = f.catalog(&[]);
        let second = f.catalog(&[]);
        assert_eq!(
            first.entries()[0].package.id(),
            second.entries()[0].package.id()
        );
        assert!(
            !f.app()
                .skills_dir()
                .join(".clew-system-skills-staging")
                .exists()
        );
    }

    #[cfg(unix)]
    #[test]
    fn alias_to_bundled_identity_is_deduplicated_as_system_not_user() {
        let f = Fixture::new();
        install_system_skills(&f.app()).unwrap();
        fs::create_dir_all(f.0.join("home/.agents")).unwrap();
        std::os::unix::fs::symlink(system_cache_root(&f.app()), f.0.join("home/.agents/skills"))
            .unwrap();
        let catalog = f.catalog(&[]);
        assert_eq!(catalog.entries().len(), 1);
        assert_eq!(catalog.entries()[0].source, SkillSource::System);
    }

    #[cfg(unix)]
    #[test]
    fn read_only_cache_parent_reports_system_diagnostic_without_hiding_project_skill() {
        use std::os::unix::fs::PermissionsExt;
        let f = Fixture::new();
        fs::create_dir_all(f.app().skills_dir()).unwrap();
        let local = f.0.join("repo/.agents/skills/local");
        fs::create_dir_all(&local).unwrap();
        fs::write(
            local.join("SKILL.md"),
            "---\nname: local\ndescription: Local\n---\nLocal body",
        )
        .unwrap();
        fs::set_permissions(f.app().skills_dir(), fs::Permissions::from_mode(0o555)).unwrap();
        let catalog = f.catalog(&[]);
        fs::set_permissions(f.app().skills_dir(), fs::Permissions::from_mode(0o755)).unwrap();
        assert!(catalog.is_complete());
        assert!(
            catalog
                .diagnostics()
                .iter()
                .any(|d| d.error == SkillError::Io(io::ErrorKind::PermissionDenied))
        );
        assert!(catalog.select_name("local", SkillAccess::Implicit).is_ok());
    }

    #[cfg(unix)]
    #[test]
    fn symlinked_managed_destination_is_not_followed_or_modified() {
        let f = Fixture::new();
        let outside = f.0.join("outside");
        fs::create_dir_all(&outside).unwrap();
        fs::create_dir_all(f.app().skills_dir()).unwrap();
        std::os::unix::fs::symlink(&outside, system_cache_root(&f.app())).unwrap();
        assert_eq!(
            install_system_skills(&f.app()),
            Err(SkillError::SystemCacheConflict)
        );
        assert_eq!(fs::read_dir(&outside).unwrap().count(), 0);
    }
}
