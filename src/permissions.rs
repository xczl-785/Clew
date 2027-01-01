//! Host-owned resource permissions for restricted commands, independent of a backend DTO.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
#[cfg(target_os = "macos")]
use unicode_normalization::UnicodeNormalization;

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum PermissionProfile {
    #[default]
    WorkspaceWrite,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum NetworkPermission {
    #[default]
    Deny,
    Allow,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct PermissionSettings {
    pub mode: crate::approvals::ApprovalMode,
    pub profile: PermissionProfile,
    pub readonly: Vec<PathBuf>,
    pub readwrite: Vec<PathBuf>,
    pub denied: Vec<PathBuf>,
    pub network: NetworkPermission,
    pub include_temp: bool,
}

impl Default for PermissionSettings {
    fn default() -> Self {
        Self {
            mode: crate::approvals::ApprovalMode::Ask,
            profile: PermissionProfile::WorkspaceWrite,
            readonly: Vec::new(),
            readwrite: Vec::new(),
            denied: Vec::new(),
            network: NetworkPermission::Deny,
            include_temp: true,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PermissionError {
    InvalidPath,
    PathUnavailable,
    InvalidWorkspace,
    InvalidCwd,
    UnsupportedRule,
    ProtectedPathConflict,
    InvalidGitMetadata,
}

impl std::fmt::Display for PermissionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::InvalidPath => "permission paths must be absolute literal filesystem paths",
            Self::PathUnavailable => "permission path cannot be resolved",
            Self::InvalidWorkspace => "permission workspace must be an existing directory",
            Self::InvalidCwd => "command cwd must be an accessible existing directory",
            Self::UnsupportedRule => "permission nesting cannot be represented by this backend",
            Self::ProtectedPathConflict => "a writable rule conflicts with host-owned protection",
            Self::InvalidGitMetadata => "git metadata pointer cannot be safely resolved",
        })
    }
}

impl std::error::Error for PermissionError {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EffectivePermissions {
    workspace: PathBuf,
    readonly: Vec<PathBuf>,
    readwrite: Vec<PathBuf>,
    denied: Vec<PathBuf>,
    network: NetworkPermission,
    include_temp: bool,
    unrestricted: bool,
    bound_repository_reads: bool,
}

/// Per-operation read-only materialization. Windows preserves its existing
/// first-creation exception; macOS Seatbelt protects missing names as well.
#[derive(Clone, Debug)]
pub struct WritePermissions {
    permissions: EffectivePermissions,
    readonly_existing: Vec<PathBuf>,
}

impl WritePermissions {
    pub fn can_write(&self, path: &Path) -> bool {
        if !self.permissions.can_read(path) {
            return false;
        }
        if self.permissions.unrestricted {
            return true;
        }
        #[cfg(windows)]
        let path = dunce::simplified(path);
        let depth = |root: &Path| {
            #[cfg(windows)]
            let root = dunce::simplified(root);
            is_within(path, root).then(|| root.components().count())
        };
        let writable = self
            .permissions
            .readwrite
            .iter()
            .filter_map(|root| depth(root))
            .max();
        let readonly = self
            .readonly_existing
            .iter()
            .filter_map(|root| restriction_contains(path, root).then(|| root.components().count()))
            .max();
        match (writable, readonly) {
            (Some(write), Some(read)) => write > read,
            (Some(_), None) => true,
            _ => false,
        }
    }
}

impl PermissionSettings {
    /// Validate the configuration without resolving a workspace or reading files.
    pub fn validate(&self) -> Result<(), PermissionError> {
        for path in self
            .readonly
            .iter()
            .chain(&self.readwrite)
            .chain(&self.denied)
        {
            validate_literal(path)?;
            if path
                .components()
                .any(|part| matches!(part, std::path::Component::ParentDir))
            {
                return Err(PermissionError::InvalidPath);
            }
            if path.parent().is_none() {
                return Err(PermissionError::UnsupportedRule);
            }
        }
        Ok(())
    }

    pub fn resolve(
        &self,
        workspace: &Path,
        protected_paths: &[PathBuf],
    ) -> Result<EffectivePermissions, PermissionError> {
        self.validate()?;
        validate_literal(workspace)?;
        let workspace =
            std::fs::canonicalize(workspace).map_err(|_| PermissionError::InvalidWorkspace)?;
        if !workspace.is_dir() || workspace.parent().is_none() {
            return Err(PermissionError::InvalidWorkspace);
        }
        if self.mode == crate::approvals::ApprovalMode::FullAccess {
            return Ok(EffectivePermissions::unrestricted(workspace));
        }
        let mut rules = Vec::new();
        add_rule(&mut rules, workspace.clone(), Access::Write)?;
        if self.include_temp {
            let temp = resolve_path(&std::env::temp_dir())?;
            if !temp.is_dir() || temp.parent().is_none() {
                return Err(PermissionError::InvalidPath);
            }
            add_rule(&mut rules, temp, Access::Write)?;
        }
        let mut explicit = Vec::new();
        for (paths, access) in [
            (&self.readonly, Access::Read),
            (&self.readwrite, Access::Write),
            (&self.denied, Access::Deny),
        ] {
            for path in paths {
                let path = resolve_path(path)?;
                add_rule(&mut explicit, path.clone(), access)?;
                add_rule(&mut rules, path, access)?;
            }
        }
        // MXC denies are recursive masks, not reopenable by a more specific grant.
        // Reject the unsupported intent rather than silently enforcing a different policy.
        for denied in rules.iter().filter(|rule| rule.access == Access::Deny) {
            if rules
                .iter()
                .any(|rule| rule.access != Access::Deny && is_within(&rule.path, &denied.path))
            {
                return Err(PermissionError::UnsupportedRule);
            }
        }
        let writable_roots: Vec<PathBuf> = rules
            .iter()
            .filter(|rule| rule.access == Access::Write)
            .map(|rule| rule.path.clone())
            .collect();
        for root in writable_roots {
            for path in metadata_paths(&root, same_path(&root, &workspace))? {
                if explicit.iter().any(|rule| same_path(&rule.path, &path))
                    || covered_by_deny(&rules, &path)
                {
                    continue;
                }
                if rules
                    .iter()
                    .any(|rule| rule.access == Access::Write && is_within(&rule.path, &path))
                {
                    return Err(PermissionError::UnsupportedRule);
                }
                add_rule(&mut rules, path, Access::Read)?;
            }
        }
        for path in protected_paths {
            let protected = resolve_path(path)?;
            if rules
                .iter()
                .any(|rule| rule.access == Access::Write && is_within(&rule.path, &protected))
            {
                return Err(PermissionError::ProtectedPathConflict);
            }
            if !covered_by_deny(&rules, &protected) {
                // Host protection is an upper bound, unlike user same-path write overrides.
                rules.retain(|rule| !same_path(&rule.path, &protected));
                add_rule(&mut rules, protected, Access::Read)?;
            }
        }
        rules.sort_by_key(|rule| path_key(&rule.path));
        let paths = |access| {
            rules
                .iter()
                .filter(|rule| rule.access == access)
                .map(|rule| rule.path.clone())
                .collect()
        };
        Ok(EffectivePermissions {
            workspace,
            readonly: paths(Access::Read),
            readwrite: paths(Access::Write),
            denied: paths(Access::Deny),
            network: self.network,
            include_temp: self.include_temp,
            unrestricted: false,
            bound_repository_reads: false,
        })
    }
}

impl EffectivePermissions {
    /// Conservative admission check; execution materializes platform existence rules.
    pub fn can_write_declared(&self, path: &Path) -> bool {
        WritePermissions {
            permissions: self.clone(),
            readonly_existing: self.readonly.clone(),
        }
        .can_write(path)
    }
    /// Move the inherited workspace grant and its relative exceptions, not the
    /// parent's writable checkout, into an explicitly requested managed checkout.
    pub fn for_isolated_worktree(&self, workspace: &Path) -> Result<Self, PermissionError> {
        let workspace =
            std::fs::canonicalize(workspace).map_err(|_| PermissionError::InvalidWorkspace)?;
        let relocate = |path: &PathBuf| {
            path.strip_prefix(&self.workspace)
                .map(|tail| workspace.join(tail))
                .unwrap_or_else(|_| path.clone())
        };
        let mut result = self.clone();
        result.readwrite = self.readwrite.iter().map(relocate).collect();
        result.readonly = self.readonly.iter().map(relocate).collect();
        result.denied = self.denied.iter().map(relocate).collect();
        result.readonly.push(self.workspace.clone());
        result.workspace = workspace;
        Ok(result)
    }

    pub fn unrestricted(workspace: PathBuf) -> Self {
        Self {
            workspace,
            readonly: Vec::new(),
            readwrite: Vec::new(),
            denied: Vec::new(),
            network: NetworkPermission::Allow,
            include_temp: false,
            unrestricted: true,
            bound_repository_reads: false,
        }
    }

    pub fn is_unrestricted(&self) -> bool {
        self.unrestricted
    }

    pub fn read_only_view(&self) -> Self {
        Self {
            workspace: self.workspace.clone(),
            readonly: vec![self.workspace.clone()],
            readwrite: Vec::new(),
            denied: self.denied.clone(),
            network: NetworkPermission::Deny,
            include_temp: false,
            unrestricted: false,
            bound_repository_reads: true,
        }
    }

    /// Explicit, action-local grants never remove denied-read restrictions.
    pub fn with_action_grants(
        &self,
        writable: &[PathBuf],
        network: bool,
    ) -> Result<Self, PermissionError> {
        let mut permissions = self.clone();
        for path in writable {
            validate_literal(path)?;
            let path = resolve_path(path)?;
            if !self.can_read(&path) {
                return Err(PermissionError::UnsupportedRule);
            }
            permissions
                .readonly
                .retain(|readonly| !same_path(readonly, &path));
            if !permissions.readwrite.contains(&path) {
                permissions.readwrite.push(path);
            }
        }
        if network {
            permissions.network = NetworkPermission::Allow;
        }
        Ok(permissions)
    }

    pub fn write_snapshot(&self) -> Result<WritePermissions, PermissionError> {
        let mut readonly_existing = Vec::new();
        for path in &self.readonly {
            match std::fs::symlink_metadata(path) {
                Ok(_) => readonly_existing.push(path.clone()),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                    #[cfg(target_os = "macos")]
                    readonly_existing.push(path.clone());
                }
                Err(_) => return Err(PermissionError::PathUnavailable),
            }
        }
        Ok(WritePermissions {
            permissions: self.clone(),
            readonly_existing,
        })
    }

    /// Read-only library-tool defaults. The caller must pass the canonical root
    /// already validated by RepositoryBinding. No filesystem scan or backend
    /// is needed; repository scope remains the responsibility of that binding.
    pub(crate) fn repository_read_only(workspace: PathBuf) -> Self {
        Self {
            readonly: vec![workspace.clone()],
            workspace,
            readwrite: Vec::new(),
            denied: Vec::new(),
            network: NetworkPermission::Deny,
            include_temp: false,
            unrestricted: false,
            bound_repository_reads: true,
        }
    }

    /// Evaluate read access for a resolved absolute path against this snapshot.
    /// This performs no filesystem resolution. Callers must check both the
    /// normalized logical path and the canonical target before accessing it,
    /// and separately enforce their own scope and handle/race guarantees.
    /// Configuration aliases are bound to their targets when the snapshot is
    /// created; this does not continuously track later alias retargeting.
    pub fn can_read(&self, path: &Path) -> bool {
        if validate_literal(path).is_err()
            || path
                .components()
                .any(|part| matches!(part, std::path::Component::ParentDir))
        {
            return false;
        }
        #[cfg(windows)]
        let path = dunce::simplified(path);
        !self.denied.iter().any(|denied| {
            #[cfg(windows)]
            let denied = dunce::simplified(denied);
            restriction_contains(path, denied)
        })
    }

    /// Scope of the model's repository tools; do not reinterpret a library or
    /// approval reviewer's workspace-only read view as broad host reading.
    pub(crate) fn can_read_with_repository_tool(&self, path: &Path) -> bool {
        (!self.bound_repository_reads || path.starts_with(&self.workspace)) && self.can_read(path)
    }

    pub fn workspace(&self) -> &Path {
        &self.workspace
    }
    pub(crate) fn contains_workspace_path(&self, path: &Path) -> bool {
        restriction_contains(path, &self.workspace)
    }
    pub fn readonly(&self) -> &[PathBuf] {
        &self.readonly
    }
    pub fn readwrite(&self) -> &[PathBuf] {
        &self.readwrite
    }
    pub fn denied(&self) -> &[PathBuf] {
        &self.denied
    }
    pub fn network(&self) -> NetworkPermission {
        self.network
    }
    pub fn include_temp(&self) -> bool {
        self.include_temp
    }
    pub fn broad_read(&self) -> bool {
        true
    }
    pub fn resolve_cwd(&self, cwd: Option<&Path>) -> Result<PathBuf, PermissionError> {
        let path = match cwd {
            None => self.workspace.clone(),
            Some(path) if path.is_absolute() => path.to_path_buf(),
            Some(path) => self.workspace.join(path),
        };
        validate_literal(&path).map_err(|_| PermissionError::InvalidCwd)?;
        let path = std::fs::canonicalize(path).map_err(|_| PermissionError::InvalidCwd)?;
        if !path.is_dir()
            || self
                .denied
                .iter()
                .any(|denied| restriction_contains(&path, denied))
        {
            return Err(PermissionError::InvalidCwd);
        }
        Ok(path)
    }
    pub fn summary(&self) -> String {
        if self.unrestricted {
            return format!(
                "Full Access at {}: filesystem sandbox disabled; network enabled. Commands still use supervised execution, timeouts and cancellation. Repository tools default to the bound workspace and keep their supported operation limits; an explicit tool cwd selects a directory for that call only.",
                self.workspace.display()
            );
        }
        #[cfg(windows)]
        let reading = "broad reading uses a fresh Windows volume snapshot per command";
        #[cfg(target_os = "macos")]
        let reading = "Seatbelt grants broad reading except explicit denied paths";
        #[cfg(not(any(windows, target_os = "macos")))]
        let reading =
            "repository access uses the host permission snapshot; no native command backend";
        format!(
            "Restricted commands: workspace-write at {}; {reading}; {} writable roots, {} read-only exceptions, {} denied paths; network {}. Changing cwd does not grant permissions. Repository file tools use the same effective permissions. An explicit tool cwd selects the scope of just that call; it does not grant writes. Additional permissions require an explicitly installed host authorization service; no automatic unsandboxed fallback.",
            self.workspace.display(),
            self.readwrite.len(),
            self.readonly.len(),
            self.denied.len(),
            if self.network == NetworkPermission::Deny {
                "denied"
            } else {
                "allowed"
            }
        )
    }
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Access {
    Read,
    Write,
    Deny,
}

struct Rule {
    path: PathBuf,
    access: Access,
}

fn add_rule(rules: &mut Vec<Rule>, path: PathBuf, access: Access) -> Result<(), PermissionError> {
    if rules.iter().any(|rule| ambiguous_case(&rule.path, &path)) {
        return Err(PermissionError::UnsupportedRule);
    }
    if let Some(rule) = rules.iter_mut().find(|rule| same_path(&rule.path, &path)) {
        rule.access = rule.access.max(access);
    } else {
        rules.push(Rule { path, access });
    }
    Ok(())
}

/// Existing ordinary aliases have already been canonicalized. Remaining case
/// differences can name distinct objects on case-sensitive Windows directories,
/// or unresolved future objects. Never use folding to grant a write override.
fn ambiguous_case(left: &Path, right: &Path) -> bool {
    #[cfg(windows)]
    {
        let mut alias = false;
        for (left, right) in left.components().zip(right.components()) {
            let fold = |component: std::path::Component<'_>| {
                component.as_os_str().to_string_lossy().to_uppercase()
            };
            if fold(left) != fold(right) {
                return false;
            }
            // Drive letter spelling is not an ambiguous directory alias.
            if left != right
                && !matches!(
                    (left, right),
                    (
                        std::path::Component::Prefix(_),
                        std::path::Component::Prefix(_)
                    )
                )
            {
                alias = true;
            }
        }
        return alias;
    }
    #[cfg(target_os = "macos")]
    for (left, right) in left.components().zip(right.components()) {
        if left != right {
            return mac_restriction_key(Path::new(left.as_os_str()))
                == mac_restriction_key(Path::new(right.as_os_str()));
        }
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    let _ = (left, right);
    #[cfg(not(windows))]
    {
        false
    }
}

fn path_key(path: &Path) -> String {
    let value = path.to_string_lossy();
    #[cfg(windows)]
    {
        value.replace('/', "\\").to_uppercase()
    }
    #[cfg(not(windows))]
    {
        value.into_owned()
    }
}

fn same_path(left: &Path, right: &Path) -> bool {
    left == right
}

fn is_within(path: &Path, parent: &Path) -> bool {
    Path::new(&path_key(path)).starts_with(Path::new(&path_key(parent)))
}

// Mac volumes may fold case and Unicode normalization. Restriction matching
// conservatively covers those aliases even before a protected name exists.
// This key NEVER grants writes; writable roots continue to use exact paths.
#[cfg(target_os = "macos")]
fn mac_restriction_key(path: &Path) -> String {
    path.to_string_lossy()
        .nfd()
        .flat_map(char::to_uppercase)
        .collect()
}

fn restriction_contains(path: &Path, parent: &Path) -> bool {
    #[cfg(target_os = "macos")]
    return Path::new(&mac_restriction_key(path))
        .starts_with(Path::new(&mac_restriction_key(parent)));
    #[cfg(windows)]
    return is_within(dunce::simplified(path), dunce::simplified(parent));
    #[cfg(not(any(windows, target_os = "macos")))]
    is_within(path, parent)
}

fn covered_by_deny(rules: &[Rule], path: &Path) -> bool {
    rules
        .iter()
        .any(|rule| rule.access == Access::Deny && restriction_contains(path, &rule.path))
}

fn validate_literal(path: &Path) -> Result<(), PermissionError> {
    let value = path.to_str().ok_or(PermissionError::InvalidPath)?;
    if !path.is_absolute() || value.contains('\0') || value.contains('*') {
        return Err(PermissionError::InvalidPath);
    }
    #[cfg(windows)]
    {
        use std::path::{Component, Prefix};
        let mut components = path.components();
        let Some(Component::Prefix(prefix)) = components.next() else {
            return Err(PermissionError::InvalidPath);
        };
        if !matches!(
            prefix.kind(),
            Prefix::Disk(_)
                | Prefix::UNC(_, _)
                | Prefix::VerbatimDisk(_)
                | Prefix::VerbatimUNC(_, _)
        ) {
            return Err(PermissionError::InvalidPath);
        }
        for component in components {
            if let Component::Normal(name) = component {
                let name = name.to_str().ok_or(PermissionError::InvalidPath)?;
                if name.contains(['?', ':']) || name.ends_with([' ', '.']) {
                    return Err(PermissionError::InvalidPath);
                }
            }
        }
    }
    #[cfg(not(windows))]
    if value.contains('?') {
        return Err(PermissionError::InvalidPath);
    }
    Ok(())
}

/// Resolve existing ancestors but preserve missing suffixes, including protected .codex.
fn resolve_path(path: &Path) -> Result<PathBuf, PermissionError> {
    validate_literal(path)?;
    let mut suffix = Vec::new();
    let mut ancestor = path;
    loop {
        match std::fs::canonicalize(ancestor) {
            Ok(mut resolved) => {
                for component in suffix.into_iter().rev() {
                    resolved.push(component);
                }
                return Ok(resolved);
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                // A dangling link is not an absent literal suffix. Do not resolve it
                // as a new path and silently discard its existing target semantics.
                if std::fs::symlink_metadata(ancestor).is_ok() {
                    return Err(PermissionError::PathUnavailable);
                }
                let name = ancestor
                    .file_name()
                    .ok_or(PermissionError::PathUnavailable)?;
                suffix.push(name.to_owned());
                ancestor = ancestor.parent().ok_or(PermissionError::PathUnavailable)?;
            }
            Err(_) => return Err(PermissionError::PathUnavailable),
        }
    }
}

fn metadata_paths(
    root: &Path,
    protect_missing_metadata: bool,
) -> Result<Vec<PathBuf>, PermissionError> {
    let mut paths = Vec::new();
    let git = root.join(".git");
    if git.is_file() {
        use std::io::Read;
        let file = std::fs::File::open(&git).map_err(|_| PermissionError::InvalidGitMetadata)?;
        let mut content = String::new();
        file.take(8193)
            .read_to_string(&mut content)
            .map_err(|_| PermissionError::InvalidGitMetadata)?;
        if content.len() > 8192 {
            return Err(PermissionError::InvalidGitMetadata);
        }
        let target = content
            .trim()
            .strip_prefix("gitdir:")
            .map(str::trim)
            .filter(|path| !path.is_empty())
            .ok_or(PermissionError::InvalidGitMetadata)?;
        let target = root.join(target);
        // Git permits relative gitdir paths, resolved against the pointer's parent.
        if !target.is_dir() {
            return Err(PermissionError::InvalidGitMetadata);
        }
        paths.push(resolve_path(&target)?);
        paths.push(resolve_path(&git)?);
    } else if git.is_dir() || protect_missing_metadata {
        paths.push(resolve_path(&git)?);
    }
    for name in [".agents", ".codex", ".aws"] {
        let path = root.join(name);
        if path.is_dir() || protect_missing_metadata {
            paths.push(resolve_path(&path)?);
        }
    }
    Ok(paths)
}

#[cfg(test)]
mod tests {
    #[cfg(windows)]
    #[test]
    fn case_conflict_requires_a_complete_nested_prefix_not_only_drive_or_first_directory() {
        use std::path::Path;
        assert!(!super::ambiguous_case(
            Path::new(r"C:\repo"),
            Path::new(r"c:\other")
        ));
        assert!(!super::ambiguous_case(
            Path::new(r"C:\Repo\a"),
            Path::new(r"c:\repo\b")
        ));
        assert!(!super::ambiguous_case(
            Path::new(r"C:\repo"),
            Path::new(r"c:\repo")
        ));
        assert!(super::ambiguous_case(
            Path::new(r"C:\Repo"),
            Path::new(r"c:\repo\child")
        ));
    }
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT: AtomicU64 = AtomicU64::new(0);

    struct Fixture(PathBuf);
    impl Fixture {
        fn new() -> Self {
            let root = Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("local/permission-tests")
                .join(format!(
                    "{}-{}",
                    std::process::id(),
                    NEXT.fetch_add(1, Ordering::Relaxed)
                ));
            std::fs::create_dir_all(root.join("workspace")).unwrap();
            Self(std::fs::canonicalize(root).unwrap())
        }
        fn workspace(&self) -> PathBuf {
            self.0.join("workspace")
        }
        fn settings(&self) -> PermissionSettings {
            PermissionSettings {
                include_temp: false,
                ..Default::default()
            }
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn workspace_default_and_external_cwd_do_not_share_write_authority() {
        let fixture = Fixture::new();
        std::fs::create_dir(fixture.0.join("external")).unwrap();
        let permissions = fixture
            .settings()
            .resolve(&fixture.workspace(), &[])
            .unwrap();
        assert_eq!(permissions.network(), NetworkPermission::Deny);
        assert!(permissions.broad_read());
        assert_eq!(permissions.readwrite(), [fixture.workspace()]);
        assert_eq!(permissions.resolve_cwd(None).unwrap(), fixture.workspace());
        assert_eq!(
            permissions
                .resolve_cwd(Some(Path::new("../external")))
                .unwrap(),
            fixture.0.join("external")
        );
        assert_eq!(permissions.readwrite(), [fixture.workspace()]);
    }

    #[test]
    fn full_access_is_explicit_and_readonly_reviewer_keeps_read_denials() {
        let fixture = Fixture::new();
        let denied = fixture.workspace().join("private");
        let settings = PermissionSettings {
            denied: vec![denied.clone()],
            include_temp: false,
            ..Default::default()
        };
        let base = settings.resolve(&fixture.workspace(), &[]).unwrap();
        assert!(!base.read_only_view().can_read(&denied));
        assert!(
            !base
                .read_only_view()
                .can_write_declared(&fixture.workspace().join("ordinary.txt"))
        );
        let full = PermissionSettings {
            mode: crate::approvals::ApprovalMode::FullAccess,
            ..settings
        }
        .resolve(&fixture.workspace(), &[])
        .unwrap();
        assert!(full.is_unrestricted());
        assert!(full.can_read(&denied));
        assert!(full.can_write_declared(&fixture.0.join("external.txt")));
        assert_eq!(full.network(), NetworkPermission::Allow);
        assert!(
            !full
                .read_only_view()
                .can_write_declared(&fixture.workspace().join("ordinary.txt"))
        );
    }

    #[test]
    fn read_access_uses_deny_not_metadata_write_protection() {
        let fixture = Fixture::new();
        let mut settings = fixture.settings();
        settings.denied.push(fixture.workspace().join("hidden"));
        let permissions = settings.resolve(&fixture.workspace(), &[]).unwrap();
        assert!(!permissions.can_read(&fixture.workspace().join("hidden/secret")));
        assert!(permissions.can_read(&fixture.workspace().join("hidden-neighbor")));
        assert!(permissions.can_read(&fixture.workspace().join(".git/config")));
        assert!(permissions.can_read(&fixture.0.join("outside/.env")));
        assert!(!permissions.can_read(Path::new("relative")));
        let unnormalized = format!(
            "{}{}hidden{}..{}visible",
            fixture.workspace().display(),
            std::path::MAIN_SEPARATOR,
            std::path::MAIN_SEPARATOR,
            std::path::MAIN_SEPARATOR,
        );
        assert!(!permissions.can_read(Path::new(&unnormalized)));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_missing_readonly_is_protected_before_first_creation() {
        let fixture = Fixture::new();
        let target = fixture.workspace().join("missing-readonly");
        let mut settings = fixture.settings();
        settings.readonly.push(target.clone());
        let permissions = settings.resolve(&fixture.workspace(), &[]).unwrap();
        assert!(!permissions.write_snapshot().unwrap().can_write(&target));
        assert!(
            !permissions
                .write_snapshot()
                .unwrap()
                .can_write(&target.join("child"))
        );
        assert!(!permissions.include_temp());
        assert!(permissions.summary().contains("Seatbelt"));
        assert!(!permissions.summary().contains("Windows volume"));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_alias_matching_never_grants_a_more_specific_write() {
        let fixture = Fixture::new();
        let mut settings = fixture.settings();
        settings.readonly.push(fixture.workspace().join("café"));
        settings
            .readwrite
            .push(fixture.workspace().join("CAFE\u{301}/writable"));
        assert_eq!(
            settings.resolve(&fixture.workspace(), &[]),
            Err(PermissionError::UnsupportedRule)
        );
    }

    #[test]
    fn standalone_readonly_snapshot_needs_no_backend_and_grants_no_write() {
        let fixture = Fixture::new();
        let permissions = EffectivePermissions::repository_read_only(fixture.workspace());
        assert_eq!(permissions.workspace(), fixture.workspace());
        assert!(permissions.readwrite().is_empty());
        assert!(permissions.can_read(&fixture.workspace().join(".env")));
        assert_eq!(permissions.network(), NetworkPermission::Deny);
    }

    #[test]
    fn missing_workspace_metadata_is_protected_without_recursive_defaults() {
        let fixture = Fixture::new();
        let extra = fixture.0.join("extra");
        std::fs::create_dir(&extra).unwrap();
        std::fs::create_dir_all(fixture.workspace().join("nested/.agents")).unwrap();
        let mut settings = fixture.settings();
        settings.readwrite.push(extra.clone());
        let permissions = settings.resolve(&fixture.workspace(), &[]).unwrap();
        for name in [".git", ".agents", ".codex", ".aws"] {
            assert!(
                permissions
                    .readonly()
                    .contains(&fixture.workspace().join(name)),
                "{name}"
            );
            assert!(!permissions.readonly().contains(&extra.join(name)));
        }
        assert!(
            !permissions
                .readonly()
                .contains(&fixture.workspace().join("nested/.agents"))
        );
    }

    #[test]
    fn workspace_metadata_regular_files_are_readonly() {
        let fixture = Fixture::new();
        for name in [".agents", ".codex", ".aws"] {
            std::fs::write(fixture.workspace().join(name), "metadata").unwrap();
        }
        let permissions = fixture
            .settings()
            .resolve(&fixture.workspace(), &[])
            .unwrap();
        for name in [".agents", ".codex", ".aws"] {
            let path = fixture.workspace().join(name);
            assert!(permissions.readonly().contains(&path));
            assert!(permissions.can_read(&path));
        }
    }

    #[test]
    fn missing_codex_and_existing_metadata_are_readonly_without_secret_blacklist() {
        let fixture = Fixture::new();
        for name in [".git", ".agents", ".aws"] {
            std::fs::create_dir(fixture.workspace().join(name)).unwrap();
        }
        let permissions = fixture
            .settings()
            .resolve(&fixture.workspace(), &[])
            .unwrap();
        for name in [".git", ".agents", ".codex", ".aws"] {
            assert!(
                permissions
                    .readonly()
                    .contains(&fixture.workspace().join(name)),
                "{name}"
            );
        }
        assert!(permissions.denied().is_empty());
        assert!(
            !permissions
                .readonly()
                .contains(&fixture.workspace().join(".env"))
        );
    }

    #[test]
    fn gitdir_pointer_protects_its_real_target() {
        let fixture = Fixture::new();
        let gitdir = fixture.0.join("git-data");
        std::fs::create_dir(&gitdir).unwrap();
        std::fs::write(fixture.workspace().join(".git"), "gitdir: ../git-data\n").unwrap();
        let permissions = fixture
            .settings()
            .resolve(&fixture.workspace(), &[])
            .unwrap();
        assert!(permissions.readonly().contains(&gitdir));
        assert!(
            permissions
                .readonly()
                .contains(&fixture.workspace().join(".git"))
        );
    }

    #[test]
    fn same_path_deny_wins_and_reopening_a_denied_subtree_is_rejected() {
        let fixture = Fixture::new();
        let hidden = fixture.workspace().join("hidden");
        let mut settings = fixture.settings();
        settings.readonly.push(hidden.clone());
        settings.readwrite.push(hidden.clone());
        settings.denied.push(hidden.clone());
        let permissions = settings.resolve(&fixture.workspace(), &[]).unwrap();
        assert!(permissions.denied().contains(&hidden));
        assert!(!permissions.readonly().contains(&hidden));
        assert!(!permissions.readwrite().contains(&hidden));
        settings.readwrite.push(hidden.join("reopened"));
        assert_eq!(
            settings.resolve(&fixture.workspace(), &[]).unwrap_err(),
            PermissionError::UnsupportedRule
        );
    }

    #[test]
    fn host_protection_cannot_be_overridden_by_a_more_specific_write() {
        let fixture = Fixture::new();
        let protected = fixture.workspace().join("app-state");
        let mut settings = fixture.settings();
        let permissions = settings
            .resolve(&fixture.workspace(), std::slice::from_ref(&protected))
            .unwrap();
        assert!(permissions.readonly().contains(&protected));
        settings.readwrite.push(protected.join("tokens"));
        assert_eq!(
            settings
                .resolve(&fixture.workspace(), &[protected])
                .unwrap_err(),
            PermissionError::ProtectedPathConflict
        );
    }

    #[test]
    fn relative_permissions_and_unknown_configuration_fail_closed() {
        let fixture = Fixture::new();
        let mut settings = fixture.settings();
        settings.readwrite.push("../outside".into());
        assert_eq!(
            settings.resolve(&fixture.workspace(), &[]).unwrap_err(),
            PermissionError::InvalidPath
        );
        assert!(
            serde_json::from_str::<PermissionSettings>(r#"{"profile":"full_access"}"#).is_err()
        );
        assert!(serde_json::from_str::<PermissionSettings>(r#"{"disable_sandbox":true}"#).is_err());
    }

    #[test]
    fn denied_cwd_and_missing_directory_are_rejected_before_execution() {
        let fixture = Fixture::new();
        let hidden = fixture.workspace().join("hidden");
        std::fs::create_dir(&hidden).unwrap();
        let mut settings = fixture.settings();
        settings.denied.push(hidden);
        let permissions = settings.resolve(&fixture.workspace(), &[]).unwrap();
        assert_eq!(
            permissions
                .resolve_cwd(Some(Path::new("hidden")))
                .unwrap_err(),
            PermissionError::InvalidCwd
        );
        assert_eq!(
            permissions
                .resolve_cwd(Some(Path::new("missing")))
                .unwrap_err(),
            PermissionError::InvalidCwd
        );
    }

    #[test]
    fn a_host_root_cannot_contain_an_implicitly_writable_workspace() {
        let fixture = Fixture::new();
        assert_eq!(
            fixture
                .settings()
                .resolve(&fixture.workspace(), std::slice::from_ref(&fixture.0))
                .unwrap_err(),
            PermissionError::ProtectedPathConflict
        );
    }

    #[test]
    fn malformed_git_pointer_is_not_silently_ignored() {
        let fixture = Fixture::new();
        std::fs::write(fixture.workspace().join(".git"), "gitdir: ../absent").unwrap();
        assert_eq!(
            fixture
                .settings()
                .resolve(&fixture.workspace(), &[])
                .unwrap_err(),
            PermissionError::InvalidGitMetadata
        );
    }

    #[test]
    fn gitdir_covering_the_workspace_is_not_mistaken_for_a_readonly_child() {
        let fixture = Fixture::new();
        std::fs::write(fixture.workspace().join(".git"), "gitdir: .").unwrap();
        assert_eq!(
            fixture
                .settings()
                .resolve(&fixture.workspace(), &[])
                .unwrap_err(),
            PermissionError::UnsupportedRule
        );
    }

    #[test]
    fn explicit_metadata_override_and_generated_protection_do_not_override_deny() {
        let fixture = Fixture::new();
        let codex = fixture.workspace().join(".codex");
        let mut settings = fixture.settings();
        settings.denied.push(codex.clone());
        let permissions = settings.resolve(&fixture.workspace(), &[]).unwrap();
        assert!(permissions.denied().contains(&codex));
        assert!(!permissions.readonly().contains(&codex));
        settings.denied.clear();
        settings.readwrite.push(codex.clone());
        let permissions = settings.resolve(&fixture.workspace(), &[]).unwrap();
        assert!(permissions.readwrite().contains(&codex));
        assert!(!permissions.readonly().contains(&codex));
    }

    #[cfg(windows)]
    #[test]
    fn unconfirmed_case_variants_cannot_merge_write_over_read() {
        let fixture = Fixture::new();
        let mut settings = fixture.settings();
        settings
            .readonly
            .push(fixture.workspace().join("AbsentData"));
        settings
            .readwrite
            .push(fixture.workspace().join("absentdata"));
        assert_eq!(
            settings.resolve(&fixture.workspace(), &[]).unwrap_err(),
            PermissionError::UnsupportedRule
        );
    }

    #[cfg(windows)]
    #[test]
    fn unconfirmed_case_variant_of_protected_metadata_is_not_an_override() {
        let fixture = Fixture::new();
        let mut settings = fixture.settings();
        settings.readwrite.push(fixture.workspace().join(".CODEX"));
        assert_eq!(
            settings.resolve(&fixture.workspace(), &[]).unwrap_err(),
            PermissionError::UnsupportedRule
        );
    }

    #[cfg(windows)]
    #[test]
    fn distinct_canonical_spellings_are_rejected_before_access_is_merged() {
        // Simulate resolver output from a case-sensitive directory. This test
        // changes no filesystem flags and does not claim native coverage.
        let mut rules = Vec::new();
        add_rule(
            &mut rules,
            PathBuf::from(r"C:\workspace\Data"),
            Access::Read,
        )
        .unwrap();
        assert_eq!(
            add_rule(
                &mut rules,
                PathBuf::from(r"C:\workspace\data"),
                Access::Write
            ),
            Err(PermissionError::UnsupportedRule)
        );
        assert_eq!(
            add_rule(
                &mut rules,
                PathBuf::from(r"C:\workspace\data\child"),
                Access::Write
            ),
            Err(PermissionError::UnsupportedRule)
        );
        assert_eq!(rules.len(), 1);
        assert!(rules[0].access == Access::Read);
    }
}
