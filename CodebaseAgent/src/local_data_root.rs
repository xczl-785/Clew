//! Immutable application directory layout. This type computes paths only;
//! storage owners retain write authorization, canonicalization and file I/O.
use std::ffi::OsString;
use std::fmt;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocalDataRoot {
    path: PathBuf,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LocalDataRootError {
    EnvironmentUnavailable(&'static str),
    UnsupportedPlatform,
}

impl fmt::Display for LocalDataRootError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EnvironmentUnavailable(name) => write!(f, "{name} is unavailable"),
            Self::UnsupportedPlatform => f.write_str("application data directory is unavailable"),
        }
    }
}
impl std::error::Error for LocalDataRootError {}

impl LocalDataRoot {
    /// An explicit application root, not its parent directory. No I/O occurs.
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    /// Capture the platform default once at the application composition root.
    pub fn resolve() -> Result<Self, LocalDataRootError> {
        Self::resolve_with(|name| std::env::var_os(name))
    }

    fn resolve_with(
        mut environment: impl FnMut(&str) -> Option<OsString>,
    ) -> Result<Self, LocalDataRootError> {
        let mut environment_path = |name: &'static str| {
            environment(name)
                .filter(|value| !value.is_empty())
                .map(PathBuf::from)
                .ok_or(LocalDataRootError::EnvironmentUnavailable(name))
        };
        #[cfg(target_os = "windows")]
        return environment_path("LOCALAPPDATA").map(|path| Self::new(path.join("CodebaseAgent")));
        #[cfg(target_os = "macos")]
        return environment_path("HOME")
            .map(|path| Self::new(path.join("Library/Application Support/CodebaseAgent")));
        #[cfg(all(unix, not(target_os = "macos")))]
        return environment_path("XDG_DATA_HOME")
            .map(|path| Self::new(path.join("codebase-agent")))
            .or_else(|_| {
                environment_path("HOME")
                    .map(|path| Self::new(path.join(".local/share/codebase-agent")))
            });
        #[allow(unreachable_code)]
        Err(LocalDataRootError::UnsupportedPlatform)
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
    pub fn config_path(&self) -> PathBuf {
        self.path.join("config.json")
    }
    pub fn settings_path(&self) -> PathBuf {
        self.path.join("settings.json")
    }
    pub fn threads_dir(&self) -> PathBuf {
        self.path.join("threads")
    }
    pub fn logs_dir(&self) -> PathBuf {
        self.path.join("logs")
    }
    pub fn skills_dir(&self) -> PathBuf {
        self.path.join("skills")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn injected_root_derives_layout_without_creating_directories() {
        let path = std::env::temp_dir()
            .join(format!("codebase-root-layout-{}", std::process::id()))
            .join("uncreated");
        assert!(!path.exists());
        let root = LocalDataRoot::new(path.clone());
        assert_eq!(root.config_path(), path.join("config.json"));
        assert_eq!(root.threads_dir(), path.join("threads"));
        assert_eq!(root.logs_dir(), path.join("logs"));
        assert!(!path.exists());
    }

    #[test]
    fn absent_and_empty_environment_are_errors() {
        assert!(LocalDataRoot::resolve_with(|_| None).is_err());
        assert!(LocalDataRoot::resolve_with(|_| Some(OsString::new())).is_err());
    }

    #[test]
    fn platform_layout_preserves_existing_default() {
        let parent = PathBuf::from("platform-parent");
        let root = LocalDataRoot::resolve_with(|_| Some(parent.clone().into_os_string())).unwrap();
        #[cfg(target_os = "windows")]
        assert_eq!(root.path(), parent.join("CodebaseAgent"));
        #[cfg(target_os = "macos")]
        assert_eq!(
            root.path(),
            parent.join("Library/Application Support/CodebaseAgent")
        );
        #[cfg(all(unix, not(target_os = "macos")))]
        assert_eq!(root.path(), parent.join("codebase-agent"));
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    #[test]
    fn unix_uses_home_only_when_xdg_missing_or_empty() {
        for xdg in [None, Some(OsString::new())] {
            let root = LocalDataRoot::resolve_with(|name| match name {
                "XDG_DATA_HOME" => xdg.clone(),
                "HOME" => Some(OsString::from("home")),
                _ => None,
            })
            .unwrap();
            assert_eq!(root.path(), Path::new("home/.local/share/codebase-agent"));
        }
    }
}
