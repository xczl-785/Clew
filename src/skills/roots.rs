use super::SkillError;
use crate::{RepositoryBinding, local_data_root::LocalDataRoot};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SkillSource {
    User,
    Application,
    Plugin,
    System,
    Project,
    Extra,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkillRoot {
    pub path: PathBuf,
    pub source: SkillSource,
}

/// A stable managed boundary, not a discoverable directory tree. Installed package
/// roots are projected from the current approved configuration at each discovery.
pub(super) fn external_pool(path: &Path) -> Option<&Path> {
    (path.file_name()?.to_str()? == "external"
        && path.parent()?.file_name()?.to_str()? == "plugins")
        .then(|| path.parent()?.parent())
        .flatten()
}

/// Derive roots without creating them. Project ancestry stops at the bound repository.
pub fn discover_roots(
    repository: &RepositoryBinding,
    discovery_cwd: &Path,
    user_home: &Path,
    application: &LocalDataRoot,
    extra: &[PathBuf],
) -> Result<Vec<SkillRoot>, SkillError> {
    if !user_home.is_absolute()
        || !application.path().is_absolute()
        || extra.iter().any(|path| !path.is_absolute())
    {
        return Err(SkillError::UnsupportedPath);
    }
    let cwd = std::fs::canonicalize(discovery_cwd).map_err(|err| SkillError::Io(err.kind()))?;
    if !cwd.is_dir() {
        return Err(SkillError::NotAFile);
    }
    let start = if cwd.starts_with(repository.root()) {
        cwd.as_path()
    } else {
        repository.root()
    };
    let mut roots = vec![
        SkillRoot {
            path: super::system_cache_root(application),
            source: SkillSource::System,
        },
        SkillRoot {
            path: user_home.join(".agents/skills"),
            source: SkillSource::User,
        },
        SkillRoot {
            path: application.skills_dir(),
            source: SkillSource::Application,
        },
    ];
    for directory in start.ancestors() {
        roots.push(SkillRoot {
            path: directory.join(".agents/skills"),
            source: SkillSource::Project,
        });
        if directory == repository.root() {
            break;
        }
    }
    roots.extend(crate::plugins::CATALOG.iter().map(|plugin| SkillRoot {
        path: plugin.skill_root(application),
        source: SkillSource::Plugin,
    }));
    roots.push(SkillRoot {
        path: application.path().join("plugins/external"),
        source: SkillSource::Plugin,
    });
    roots.extend(extra.iter().cloned().map(|path| SkillRoot {
        path,
        source: SkillSource::Extra,
    }));
    let mut seen = std::collections::HashSet::new();
    roots.retain(|root| {
        seen.insert(std::fs::canonicalize(&root.path).unwrap_or_else(|_| root.path.clone()))
    });
    Ok(roots)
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
                "skills-roots-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            std::fs::create_dir_all(path.join("repo/module/deep")).unwrap();
            Self(path)
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn derives_default_sources_and_only_current_project_ancestry() {
        let fixture = Fixture::new();
        let repository = RepositoryBinding::new(fixture.0.join("repo")).unwrap();
        let cwd = std::fs::canonicalize(fixture.0.join("repo/module/deep")).unwrap();
        let home = fixture.0.join("home");
        let application = LocalDataRoot::new(fixture.0.join("app"));
        let roots = discover_roots(&repository, &cwd, &home, &application, &[]).unwrap();
        assert!(roots.contains(&SkillRoot {
            path: home.join(".agents/skills"),
            source: SkillSource::User
        }));
        assert!(roots.contains(&SkillRoot {
            path: application.path().join("skills"),
            source: SkillSource::Application
        }));
        let project: Vec<_> = roots
            .iter()
            .filter(|r| r.source == SkillSource::Project)
            .map(|r| r.path.clone())
            .collect();
        assert_eq!(
            project,
            vec![
                cwd.join(".agents/skills"),
                repository.root().join("module/.agents/skills"),
                repository.root().join(".agents/skills")
            ]
        );
        assert!(roots.iter().any(|r| r.source == SkillSource::System
            && r.path == super::super::system_cache_root(&application)));
        assert!(!application.path().exists());
    }

    #[test]
    fn outside_cwd_falls_back_to_bound_repository_and_extra_roots_are_explicit() {
        let fixture = Fixture::new();
        let repository = RepositoryBinding::new(fixture.0.join("repo")).unwrap();
        let extra = fixture.0.join("extra");
        let roots = discover_roots(
            &repository,
            &fixture.0,
            &fixture.0.join("home"),
            &LocalDataRoot::new(fixture.0.join("app")),
            std::slice::from_ref(&extra),
        )
        .unwrap();
        assert_eq!(
            roots
                .iter()
                .filter(|r| r.source == SkillSource::Project)
                .count(),
            1
        );
        assert!(roots.contains(&SkillRoot {
            path: extra,
            source: SkillSource::Extra
        }));
    }
}
