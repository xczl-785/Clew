//! Local method packages. Discovery grants package access, never repository or execution rights.
mod catalog;
mod facts;
mod input;
mod package;
mod roots;
mod session;
mod system;
mod tool;
mod watch;

pub use facts::{SkillContext, SkillUsageItem, SkillUsageManifest, SkillUsageStatus, SkillUse};
pub use input::skill_mentions;
pub use session::{PreparedSkills, SkillRefreshOutcome, SkillSelection, SkillsSession};
pub use tool::{prepare_skill_tool, skill_tool_specs};

use std::path::{Path, PathBuf};

pub use catalog::{SkillAccess, SkillCatalog, SkillDiagnostic, SkillEntry};
pub use roots::{SkillRoot, SkillSource, discover_roots};
pub use system::{install_system_skills, system_cache_root};

#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SkillId(pub(crate) PathBuf);

impl SkillId {
    pub fn path(&self) -> &Path {
        &self.0
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkillPackage {
    pub(crate) id: SkillId,
    pub(crate) root: PathBuf,
    pub(crate) name: String,
    pub(crate) description: String,
    pub(crate) display_name: Option<String>,
    pub(crate) short_description: Option<String>,
    pub(crate) allow_implicit_invocation: bool,
}

impl SkillPackage {
    pub fn id(&self) -> &SkillId {
        &self.id
    }
    pub fn root(&self) -> &Path {
        &self.root
    }
    pub fn name(&self) -> &str {
        &self.name
    }
    pub fn description(&self) -> &str {
        &self.description
    }
    pub fn display_name(&self) -> &str {
        self.display_name.as_deref().unwrap_or(&self.name)
    }
    pub fn short_description(&self) -> &str {
        self.short_description
            .as_deref()
            .unwrap_or(&self.description)
    }
    pub fn allows_implicit_invocation(&self) -> bool {
        self.allow_implicit_invocation
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkillDocument {
    pub(crate) package: SkillPackage,
    pub(crate) content: String,
}

impl SkillDocument {
    pub fn package(&self) -> &SkillPackage {
        &self.package
    }
    pub fn content(&self) -> &str {
        &self.content
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkillResource {
    pub(crate) relative_path: PathBuf,
    pub(crate) content: String,
    pub(crate) start_line: usize,
    pub(crate) end_line: usize,
    pub(crate) has_more: bool,
}

impl SkillResource {
    pub fn relative_path(&self) -> &Path {
        &self.relative_path
    }
    pub fn content(&self) -> &str {
        &self.content
    }
    pub fn start_line(&self) -> usize {
        self.start_line
    }
    pub fn end_line(&self) -> usize {
        self.end_line
    }
    pub fn has_more(&self) -> bool {
        self.has_more
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SkillError {
    ExecutionUnavailable,
    Io(std::io::ErrorKind),
    NotFound,
    NotAFile,
    InvalidPackage,
    InvalidPolicy,
    InvalidInterface,
    InvalidUtf8,
    FileTooLarge,
    AbsolutePath,
    ParentTraversal,
    PathEscapesPackage,
    InvalidRange,
    LineOutOfBounds,
    Cancelled,
    Disabled,
    ExplicitOnly,
    UnknownSkill,
    AmbiguousName,
    IncompleteCatalog,
    SelectionChanged,
    InvalidLimits,
    UnsupportedPath,
    SystemCacheConflict,
}

impl std::fmt::Display for SkillError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}
impl std::error::Error for SkillError {}

#[derive(Debug, Clone)]
pub struct SkillLimits {
    pub max_package_bytes: u64,
    pub max_resource_file_bytes: u64,
    pub max_resource_bytes: usize,
    pub max_resource_lines: usize,
    pub max_depth: usize,
    pub max_entries_per_root: usize,
    pub max_candidates: usize,
    pub max_diagnostics: usize,
    pub max_catalog_bytes: usize,
}

impl Default for SkillLimits {
    fn default() -> Self {
        Self {
            max_package_bytes: 64 * 1024,
            max_resource_file_bytes: 1024 * 1024,
            max_resource_bytes: 32 * 1024,
            max_resource_lines: 200,
            max_depth: 8,
            max_entries_per_root: 10_000,
            max_candidates: 512,
            max_diagnostics: 128,
            max_catalog_bytes: 64 * 1024,
        }
    }
}

impl SkillLimits {
    pub(crate) fn validate(&self) -> Result<(), SkillError> {
        if self.max_package_bytes == 0
            || self.max_package_bytes == u64::MAX
            || self.max_resource_file_bytes == 0
            || self.max_resource_file_bytes == u64::MAX
            || self.max_resource_bytes == 0
            || self.max_resource_lines == 0
            || self.max_entries_per_root == 0
            || self.max_candidates == 0
            || self.max_diagnostics == 0
            || self.max_catalog_bytes == 0
        {
            Err(SkillError::InvalidLimits)
        } else {
            Ok(())
        }
    }
}
