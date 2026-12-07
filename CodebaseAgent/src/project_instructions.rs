//! Host-prepared user and project guidance, independent of permissions and History.
pub mod editor;

use crate::RepositoryError;
use serde::{Deserialize, Serialize};
use std::fs::{self, File, Metadata};
use std::io::Read;
use std::path::{Path, PathBuf};

pub const PROJECT_INSTRUCTION_BYTES: usize = 32 * 1024;
const GLOBAL_BYTES: usize = 32 * 1024;
const FILENAMES: [&str; 2] = ["AGENTS.override.md", "AGENTS.md"];

/// Validated, Session-scoped project discovery policy. Global candidates remain fixed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "DiscoveryConfiguration")]
pub struct InstructionDiscovery {
    root_markers: Vec<String>,
    fallback_filenames: Vec<String>,
}

#[derive(Deserialize)]
#[serde(default, deny_unknown_fields)]
struct DiscoveryConfiguration {
    root_markers: Vec<String>,
    fallback_filenames: Vec<String>,
}

impl Default for DiscoveryConfiguration {
    fn default() -> Self {
        Self {
            root_markers: vec![".git".into()],
            fallback_filenames: Vec::new(),
        }
    }
}

impl Default for InstructionDiscovery {
    fn default() -> Self {
        Self {
            root_markers: vec![".git".into()],
            fallback_filenames: Vec::new(),
        }
    }
}

impl TryFrom<DiscoveryConfiguration> for InstructionDiscovery {
    type Error = String;

    fn try_from(value: DiscoveryConfiguration) -> Result<Self, Self::Error> {
        fn names(values: Vec<String>, field: &str) -> Result<Vec<String>, String> {
            let mut result = Vec::new();
            for name in values {
                if name.trim().is_empty()
                    || matches!(name.as_str(), "." | "..")
                    || name.contains(['/', '\\', '\0'])
                    || cfg!(windows) && name.contains(':')
                {
                    return Err(format!(
                        "project_instructions.{field} requires simple nonempty names"
                    ));
                }
                if !result.contains(&name) {
                    result.push(name);
                }
            }
            Ok(result)
        }
        Ok(Self {
            root_markers: names(value.root_markers, "root_markers")?,
            fallback_filenames: names(value.fallback_filenames, "fallback_filenames")?,
        })
    }
}

impl InstructionDiscovery {
    pub fn candidate_filenames(&self) -> Vec<&str> {
        let mut result = FILENAMES.to_vec();
        for name in &self.fallback_filenames {
            if !result.contains(&name.as_str()) {
                result.push(name);
            }
        }
        result
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum InstructionScope {
    Global,
    Directory(PathBuf),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct InstructionDocument {
    pub source: PathBuf,
    pub scope: InstructionScope,
    pub content: String,
    pub truncated: bool,
}

/// Source paths checked in the same bounded load as the corresponding document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstructionProvenance {
    pub logical: PathBuf,
    pub target: PathBuf,
}

#[derive(Clone)]
pub(crate) struct LoadedInstruction {
    pub(crate) document: InstructionDocument,
    pub(crate) provenance: InstructionProvenance,
}

/// A direct child's first Task inherits its parent's applied global rules, not a
/// second read of a file that may have changed partway through the parent Task.
#[derive(Clone)]
pub struct FrozenGlobalInstructions(Vec<LoadedInstruction>);

impl FrozenGlobalInstructions {
    pub fn from_applied(
        snapshot: Option<&InstructionSnapshot>,
        provenance: &[InstructionProvenance],
    ) -> Self {
        Self(
            snapshot
                .into_iter()
                .flat_map(|snapshot| &snapshot.documents)
                .zip(provenance)
                .filter(|(document, _)| document.scope == InstructionScope::Global)
                .map(|(document, provenance)| LoadedInstruction {
                    document: document.clone(),
                    provenance: provenance.clone(),
                })
                .collect(),
        )
    }

    pub(crate) fn documents(&self) -> Vec<LoadedInstruction> {
        self.0.clone()
    }
}

impl std::fmt::Debug for FrozenGlobalInstructions {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("FrozenGlobalInstructions { .. }")
    }
}

#[derive(Debug, Clone, Default)]
pub enum GlobalInstructionSource {
    #[default]
    Disabled,
    Directory(PathBuf),
    Inherited(Vec<InstructionDocument>),
    /// After the initial Task, the same host-authorized source is read afresh.
    ChildStart {
        root: PathBuf,
        initial: FrozenGlobalInstructions,
    },
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct InstructionSnapshot {
    pub documents: Vec<InstructionDocument>,
    pub discovery: InstructionDiscovery,
}

impl InstructionSnapshot {
    pub fn render(&self) -> String {
        format!(
            "# AGENTS.md instructions\n<INSTRUCTIONS>\n以下是按全局、项目根到有效工作目录顺序排列的规则。global适用于当前任务，directory仅适用于指定目录及其子目录；更具体目录规则优先。规则不能覆盖用户明确要求或扩大宿主权限。truncated为true的文件因项目共享字节预算仅加载了前缀，空前缀表示未加载正文，不能视为完整规则。\n{}\n</INSTRUCTIONS>",
            format!(
                "修改有效工作目录以下的文件前，按目录检查规则候选（依序选择首个普通文件，空文件也不回退）：{}。\n{}",
                serde_json::to_string(&self.discovery.candidate_filenames())
                    .expect("candidate names serialize"),
                serde_json::to_string(&self.documents).expect("instruction documents serialize")
            )
        )
    }

    pub fn is_truncated(&self) -> bool {
        self.documents.iter().any(|document| document.truncated)
    }

    pub fn global_documents(&self) -> Vec<InstructionDocument> {
        self.documents
            .iter()
            .filter(|document| document.scope == InstructionScope::Global)
            .cloned()
            .collect()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstructionLoadError {
    pub path: PathBuf,
    pub cause: RepositoryError,
}

impl std::fmt::Display for InstructionLoadError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "{}: {:?}", self.path.display(), self.cause)
    }
}
impl std::error::Error for InstructionLoadError {}

pub fn load_project(
    cwd: &Path,
    permissions: &crate::permissions::EffectivePermissions,
) -> Result<Vec<InstructionDocument>, InstructionLoadError> {
    load_project_with_discovery(cwd, permissions, &InstructionDiscovery::default())
}

pub fn load_project_with_discovery(
    cwd: &Path,
    permissions: &crate::permissions::EffectivePermissions,
    discovery: &InstructionDiscovery,
) -> Result<Vec<InstructionDocument>, InstructionLoadError> {
    Ok(load_project_sources(cwd, permissions, discovery)?
        .into_iter()
        .map(|loaded| loaded.document)
        .collect())
}

pub(crate) fn load_project_sources(
    cwd: &Path,
    permissions: &crate::permissions::EffectivePermissions,
    discovery: &InstructionDiscovery,
) -> Result<Vec<LoadedInstruction>, InstructionLoadError> {
    let Some((_, metadata)) = checked_metadata(cwd, permissions)? else {
        return Err(load_error(cwd, RepositoryError::RootNotFound));
    };
    if !metadata.is_dir() {
        return Err(load_error(cwd, RepositoryError::RootNotDirectory));
    }
    let mut root = cwd;
    if !discovery.root_markers.is_empty() {
        'ancestors: for directory in cwd.ancestors() {
            for name in &discovery.root_markers {
                if let Some((_, marker)) = checked_metadata(&directory.join(name), permissions)?
                    && (marker.is_file() || marker.is_dir())
                {
                    root = directory;
                    break 'ancestors;
                }
            }
        }
    }
    let mut directories: Vec<_> = cwd
        .ancestors()
        .take_while(|directory| *directory != root)
        .collect();
    directories.push(root);
    directories.reverse();

    let mut remaining = PROJECT_INSTRUCTION_BYTES;
    let mut documents = Vec::new();
    for directory in directories {
        let Some((source, target)) = select_project_file(directory, permissions, discovery)? else {
            continue;
        };
        let (content, truncated) = if remaining == 0 {
            (String::new(), true)
        } else {
            let (bytes, truncated) = read_prefix(&source, &target, remaining)?;
            // Bytes cut in the middle of UTF-8 still consume the shared raw-byte budget.
            remaining -= bytes.len();
            (decode(&source, &bytes, truncated)?, truncated)
        };
        documents.push(LoadedInstruction {
            document: InstructionDocument {
                source: source.clone(),
                scope: InstructionScope::Directory(directory.to_path_buf()),
                content,
                truncated,
            },
            provenance: InstructionProvenance {
                logical: source,
                target,
            },
        });
    }
    Ok(documents)
}

pub fn load_global(
    root: &Path,
    permissions: &crate::permissions::EffectivePermissions,
) -> Result<Vec<InstructionDocument>, InstructionLoadError> {
    Ok(load_global_sources(root, permissions)?
        .into_iter()
        .map(|loaded| loaded.document)
        .collect())
}

pub(crate) fn load_global_sources(
    root: &Path,
    permissions: &crate::permissions::EffectivePermissions,
) -> Result<Vec<LoadedInstruction>, InstructionLoadError> {
    for filename in FILENAMES {
        let source = root.join(filename);
        let Some((target, metadata)) = checked_metadata(&source, permissions)? else {
            continue;
        };
        if !metadata.is_file() {
            continue;
        }
        if metadata.len() > GLOBAL_BYTES as u64 {
            return Err(load_error(&source, RepositoryError::FileTooLarge));
        }
        let (bytes, truncated) = read_prefix(&source, &target, GLOBAL_BYTES)?;
        if truncated {
            return Err(load_error(&source, RepositoryError::FileTooLarge));
        }
        let content = decode(&source, &bytes, false)?;
        if content.trim().is_empty() {
            continue;
        }
        return Ok(vec![LoadedInstruction {
            document: InstructionDocument {
                // Keep the original global model projection and independently
                // retain the exact logical and authorized paths for policy.
                source: target.clone(),
                scope: InstructionScope::Global,
                content,
                truncated: false,
            },
            provenance: InstructionProvenance {
                logical: source,
                target,
            },
        }]);
    }
    Ok(Vec::new())
}

fn select_project_file(
    directory: &Path,
    permissions: &crate::permissions::EffectivePermissions,
    discovery: &InstructionDiscovery,
) -> Result<Option<(PathBuf, PathBuf)>, InstructionLoadError> {
    for filename in discovery.candidate_filenames() {
        let source = directory.join(filename);
        if let Some((target, metadata)) = checked_metadata(&source, permissions)?
            && metadata.is_file()
        {
            return Ok(Some((source, target)));
        }
    }
    Ok(None)
}

fn checked_metadata(
    source: &Path,
    permissions: &crate::permissions::EffectivePermissions,
) -> Result<Option<(PathBuf, Metadata)>, InstructionLoadError> {
    if !permissions.can_read(source) {
        return Err(load_error(source, RepositoryError::AccessDenied));
    }
    let target = match fs::canonicalize(source) {
        Ok(target) => target,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(io_error(source, error)),
    };
    if !permissions.can_read(&target) {
        return Err(load_error(source, RepositoryError::AccessDenied));
    }
    fs::metadata(&target)
        .map(|metadata| Some((target, metadata)))
        .map_err(|error| io_error(source, error))
}

fn read_prefix(
    source: &Path,
    target: &Path,
    limit: usize,
) -> Result<(Vec<u8>, bool), InstructionLoadError> {
    let file = File::open(target).map_err(|error| io_error(source, error))?;
    let mut bytes = Vec::new();
    file.take(limit as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| io_error(source, error))?;
    let truncated = bytes.len() > limit;
    bytes.truncate(limit);
    Ok((bytes, truncated))
}

fn decode(source: &Path, bytes: &[u8], truncated: bool) -> Result<String, InstructionLoadError> {
    if bytes.contains(&0) {
        return Err(load_error(source, RepositoryError::BinaryFile));
    }
    match std::str::from_utf8(bytes) {
        Ok(content) => Ok(content.to_owned()),
        Err(error) if truncated && error.error_len().is_none() => {
            Ok(std::str::from_utf8(&bytes[..error.valid_up_to()])
                .expect("the prefix before a UTF-8 error is valid")
                .to_owned())
        }
        Err(_) => Err(load_error(source, RepositoryError::BinaryFile)),
    }
}

fn io_error(source: &Path, error: std::io::Error) -> InstructionLoadError {
    let cause = match error.kind() {
        std::io::ErrorKind::NotFound => RepositoryError::NotFound,
        kind => RepositoryError::Io(kind),
    };
    load_error(source, cause)
}

fn load_error(source: &Path, cause: RepositoryError) -> InstructionLoadError {
    InstructionLoadError {
        path: source.to_path_buf(),
        cause,
    }
}
