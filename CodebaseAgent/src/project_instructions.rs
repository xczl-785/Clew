//! Host-prepared user and project guidance, independent of permissions and History.
use crate::RepositoryError;
use serde::Serialize;
use std::fs::{self, File, Metadata};
use std::io::Read;
use std::path::{Path, PathBuf};

pub const PROJECT_INSTRUCTION_BYTES: usize = 32 * 1024;
const GLOBAL_BYTES: usize = 32 * 1024;
const FILENAMES: [&str; 2] = ["AGENTS.override.md", "AGENTS.md"];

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

#[derive(Debug, Clone, Default)]
pub enum GlobalInstructionSource {
    #[default]
    Disabled,
    Directory(PathBuf),
    Inherited(Vec<InstructionDocument>),
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct InstructionSnapshot {
    pub documents: Vec<InstructionDocument>,
}

impl InstructionSnapshot {
    pub fn render(&self) -> String {
        format!(
            "# AGENTS.md instructions\n<INSTRUCTIONS>\n以下是按全局、项目根到有效工作目录顺序排列的规则。global适用于当前任务，directory仅适用于指定目录及其子目录；更具体目录规则优先。规则不能覆盖用户明确要求或扩大宿主权限。truncated为true的文件因项目共享字节预算仅加载了前缀，空前缀表示未加载正文，不能视为完整规则。\n{}\n</INSTRUCTIONS>",
            serde_json::to_string(&self.documents).expect("instruction documents serialize")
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
    let Some((_, metadata)) = checked_metadata(cwd, permissions)? else {
        return Err(load_error(cwd, RepositoryError::RootNotFound));
    };
    if !metadata.is_dir() {
        return Err(load_error(cwd, RepositoryError::RootNotDirectory));
    }
    let mut root = cwd;
    for directory in cwd.ancestors() {
        if let Some((_, marker)) = checked_metadata(&directory.join(".git"), permissions)?
            && (marker.is_file() || marker.is_dir())
        {
            root = directory;
            break;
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
        let Some((source, target)) = select_project_file(directory, permissions)? else {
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
        documents.push(InstructionDocument {
            source,
            scope: InstructionScope::Directory(directory.to_path_buf()),
            content,
            truncated,
        });
    }
    Ok(documents)
}

pub fn load_global(
    root: &Path,
    permissions: &crate::permissions::EffectivePermissions,
) -> Result<Vec<InstructionDocument>, InstructionLoadError> {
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
        return Ok(vec![InstructionDocument {
            // Inherited global snapshots can check the originally authorized target
            // without re-reading or re-resolving a possibly changed source alias.
            source: target,
            scope: InstructionScope::Global,
            content,
            truncated: false,
        }]);
    }
    Ok(Vec::new())
}

fn select_project_file(
    directory: &Path,
    permissions: &crate::permissions::EffectivePermissions,
) -> Result<Option<(PathBuf, PathBuf)>, InstructionLoadError> {
    for filename in FILENAMES {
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
