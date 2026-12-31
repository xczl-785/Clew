//! Read-only child discovery and durable coordination lifecycle metadata.
use crate::{ConversationCatalog, JsonlThreadStore, ModelProtocol, ReasoningPolicy};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SavedModelIdentity {
    pub profile_name: String,
    pub service_id: String,
    pub model: String,
    #[serde(with = "protocol")]
    pub protocol: ModelProtocol,
    pub reasoning: ReasoningPolicy,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SubagentRecordState {
    Restorable,
    Closed,
    Legacy,
    Unavailable(String),
}
#[derive(Clone, Debug)]
pub struct SubagentCatalogEntry {
    pub thread_id: String,
    pub name: String,
    pub state: SubagentRecordState,
    pub model: Option<SavedModelIdentity>,
    pub path: PathBuf,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Metadata {
    version: u32,
    parent_thread_id: String,
    thread_id: String,
    name: String,
    model: SavedModelIdentity,
    closed: bool,
}

#[derive(Clone)]
pub struct SubagentCatalog {
    catalog: ConversationCatalog,
}
impl SubagentCatalog {
    pub fn new(catalog: &ConversationCatalog) -> Self {
        Self {
            catalog: catalog.clone(),
        }
    }
    fn directory(&self) -> Result<PathBuf, String> {
        let workspace = self.catalog.workspace_dir();
        if fs::canonicalize(workspace).map_err(err)? != workspace
            || workspace.starts_with(self.catalog.repository().root())
        {
            return Err("subagent workspace boundary changed".into());
        }
        let directory = workspace.join("subagents");
        if fs::canonicalize(&directory).map_err(err)? != directory || !directory.is_dir() {
            return Err("subagent directory boundary changed".into());
        }
        Ok(directory)
    }
    fn path(&self, id: &str) -> Result<PathBuf, String> {
        if id.is_empty()
            || !id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
        {
            return Err("invalid child identity".into());
        }
        let path = self.directory()?.join(format!("{id}.jsonl"));
        regular_file(&path)?;
        Ok(path)
    }
    pub fn lookup(&self, parent: &str, id: &str) -> Result<SubagentCatalogEntry, String> {
        let path = self.path(id)?;
        let inspection = JsonlThreadStore::inspect(&path)
            .map_err(|e| format!("child inspection failed: {e:?}"))?;
        let origin = inspection.subagent_origin().ok_or("not a child thread")?;
        if inspection.thread_id() != id
            || origin.parent_thread_id() != parent
            || (inspection.repository() != self.catalog.repository()
                && !crate::worktrees::binding_belongs_to(
                    inspection.repository(),
                    self.catalog.repository(),
                    id,
                ))
        {
            return Err("child identity, parent or repository mismatch".into());
        }
        Ok(self.entry(parent, id, origin.name(), path))
    }
    /// Identity-only discovery for display. The selected conversation's complete
    /// committed prefix is validated by the display reader, never by this scan.
    pub fn lookup_for_view(&self, parent: &str, id: &str) -> Result<SubagentCatalogEntry, String> {
        let path = self.path(id)?;
        let header = JsonlThreadStore::inspect_header(&path)
            .map_err(|error| format!("child header inspection failed: {error:?}"))?;
        let origin = header
            .subagent_origin
            .as_ref()
            .ok_or("not a child thread")?;
        if header.thread_id != id
            || origin.parent_thread_id() != parent
            || (&header.repository != self.catalog.repository()
                && !crate::worktrees::binding_belongs_to(
                    &header.repository,
                    self.catalog.repository(),
                    id,
                ))
        {
            return Err("child identity, parent or repository mismatch".into());
        }
        Ok(self.entry(parent, id, origin.name(), path))
    }
    fn entry(&self, parent: &str, id: &str, name: &str, path: PathBuf) -> SubagentCatalogEntry {
        let mut entry = SubagentCatalogEntry {
            thread_id: id.into(),
            name: name.into(),
            state: SubagentRecordState::Legacy,
            model: None,
            path: path.clone(),
        };
        match self.metadata(&path, parent, id, name) {
            Ok(Some(metadata)) => {
                entry.state = if metadata.closed {
                    SubagentRecordState::Closed
                } else {
                    SubagentRecordState::Restorable
                };
                entry.model = Some(metadata.model);
            }
            Ok(None) => {}
            Err(error) => entry.state = SubagentRecordState::Unavailable(error),
        }
        entry
    }
    pub fn list(&self, parent: &str) -> Result<Vec<SubagentCatalogEntry>, String> {
        self.list_inner(parent, false)
    }
    /// Reads directory membership, immutable headers and lifecycle metadata only.
    pub fn list_for_view(&self, parent: &str) -> Result<Vec<SubagentCatalogEntry>, String> {
        self.list_inner(parent, true)
    }
    fn list_inner(
        &self,
        parent: &str,
        for_view: bool,
    ) -> Result<Vec<SubagentCatalogEntry>, String> {
        if !self.catalog.workspace_dir().join("subagents").exists() {
            return Ok(Vec::new());
        }
        let mut result = Vec::new();
        for file in fs::read_dir(self.directory()?).map_err(err)? {
            let file = file.map_err(err)?;
            let path = file.path();
            if let Some(id) = path
                .file_name()
                .and_then(|s| s.to_str())
                .and_then(|s| s.strip_suffix(".lifecycle.json"))
            {
                let log = path.with_file_name(format!("{id}.jsonl"));
                if !log.try_exists().map_err(err)? && regular_file(&path).is_ok() {
                    let metadata = fs::read(&path)
                        .ok()
                        .and_then(|bytes| serde_json::from_slice::<Metadata>(&bytes).ok());
                    if let Some(metadata) = metadata
                        && self
                            .metadata(&log, parent, id, &metadata.name)
                            .ok()
                            .flatten()
                            .is_some()
                    {
                        result.push(SubagentCatalogEntry {
                            thread_id: id.into(),
                            name: metadata.name,
                            state: SubagentRecordState::Unavailable("child history missing".into()),
                            model: Some(metadata.model),
                            path: log,
                        });
                    }
                }
                continue;
            }
            if path.extension().and_then(|e| e.to_str()) != Some("jsonl")
                || !file.file_type().map_err(err)?.is_file()
            {
                continue;
            }
            let Some(id) = path.file_stem().and_then(|s| s.to_str()) else {
                continue;
            };
            let lookup = if for_view {
                self.lookup_for_view(parent, id)
            } else {
                self.lookup(parent, id)
            };
            match lookup {
                Ok(entry) => result.push(entry),
                Err(error) => {
                    // Only an independently validated lifecycle record may attribute
                    // a damaged log to a parent. Never infer relations from filenames.
                    let metadata_path = path.with_extension("lifecycle.json");
                    let metadata = regular_file(&metadata_path)
                        .ok()
                        .and_then(|_| fs::read(&metadata_path).ok())
                        .and_then(|bytes| serde_json::from_slice::<Metadata>(&bytes).ok());
                    if let Some(metadata) = metadata
                        && self
                            .metadata(&path, parent, id, &metadata.name)
                            .ok()
                            .flatten()
                            .is_some()
                    {
                        result.push(SubagentCatalogEntry {
                            thread_id: id.into(),
                            name: metadata.name,
                            state: SubagentRecordState::Unavailable(error),
                            model: Some(metadata.model),
                            path,
                        });
                    }
                }
            }
        }
        result.sort_by(|a, b| a.thread_id.cmp(&b.thread_id));
        Ok(result)
    }
    pub fn register(
        &self,
        parent: &str,
        id: &str,
        name: &str,
        model: SavedModelIdentity,
    ) -> Result<(), String> {
        let entry = self.lookup(parent, id)?;
        if entry.name != name || entry.state != SubagentRecordState::Legacy {
            return Err("child lifecycle already registered or invalid".into());
        }
        let target = entry.path.with_extension("lifecycle.json");
        let _lock = crate::thread_store::acquire_thread_lock(&target)
            .map_err(|e| format!("lifecycle lock: {e:?}"))?;
        if target.try_exists().map_err(err)? {
            return Err("child lifecycle already exists".into());
        }
        write_metadata(
            &target,
            &Metadata {
                version: 1,
                parent_thread_id: parent.into(),
                thread_id: id.into(),
                name: name.into(),
                model,
                closed: false,
            },
        )
    }
    /// Caller may skip the thread lock only while owning this child's live driver.
    pub fn close(&self, parent: &str, id: &str, require_idle: bool) -> Result<(), String> {
        let path = self.path(id)?;
        let _thread_lock = if require_idle {
            Some(
                crate::thread_store::acquire_thread_lock(&path)
                    .map_err(|e| format!("child occupied: {e:?}"))?,
            )
        } else {
            None
        };
        let target = path.with_extension("lifecycle.json");
        let _metadata_lock = crate::thread_store::acquire_thread_lock(&target)
            .map_err(|e| format!("lifecycle lock: {e:?}"))?;
        let entry = self.lookup(parent, id)?;
        let mut metadata = self
            .metadata(&path, parent, id, &entry.name)?
            .ok_or("legacy child has no recoverable lifecycle")?;
        if metadata.closed {
            return Ok(());
        }
        metadata.closed = true;
        write_metadata(&target, &metadata)
    }
    fn metadata(
        &self,
        path: &Path,
        parent: &str,
        id: &str,
        name: &str,
    ) -> Result<Option<Metadata>, String> {
        let path = path.with_extension("lifecycle.json");
        match fs::symlink_metadata(&path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(err(e)),
            Ok(_) => {}
        }
        regular_file(&path)?;
        let metadata: Metadata = serde_json::from_slice(&fs::read(&path).map_err(err)?)
            .map_err(|e| format!("invalid child lifecycle: {e}"))?;
        if metadata.version != 1
            || metadata.parent_thread_id != parent
            || metadata.thread_id != id
            || metadata.name != name
            || name.trim().is_empty()
            || id.is_empty()
            || !id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
            || metadata.model.profile_name.is_empty()
            || metadata.model.service_id.is_empty()
            || metadata.model.model.is_empty()
        {
            return Err("child lifecycle identity mismatch".into());
        }
        Ok(Some(metadata))
    }
}
fn err(error: std::io::Error) -> String {
    format!("subagent storage: {error}")
}
fn regular_file(path: &Path) -> Result<(), String> {
    if !fs::symlink_metadata(path)
        .map_err(err)?
        .file_type()
        .is_file()
        || fs::canonicalize(path).map_err(err)? != path
    {
        return Err("subagent file boundary changed".into());
    }
    Ok(())
}
fn write_metadata(target: &Path, value: &Metadata) -> Result<(), String> {
    if target.try_exists().map_err(err)? {
        regular_file(target)?;
    }
    let temporary = target.with_extension(format!(
        "tmp-{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos()
    ));
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temporary)
        .map_err(err)?;
    let bytes = serde_json::to_vec(value).expect("serializable metadata");
    let result = file.write_all(&bytes).and_then(|_| file.sync_all());
    drop(file);
    let result = result.and_then(|_| replace(&temporary, target));
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result.map_err(err)
}
#[cfg(windows)]
fn replace(source: &Path, destination: &Path) -> std::io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::{
        MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, MoveFileExW,
    };
    let source: Vec<u16> = source.as_os_str().encode_wide().chain(Some(0)).collect();
    let destination: Vec<u16> = destination
        .as_os_str()
        .encode_wide()
        .chain(Some(0))
        .collect();
    if unsafe {
        MoveFileExW(
            source.as_ptr(),
            destination.as_ptr(),
            MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
        )
    } == 0
    {
        Err(std::io::Error::last_os_error())
    } else {
        Ok(())
    }
}
#[cfg(not(windows))]
fn replace(source: &Path, destination: &Path) -> std::io::Result<()> {
    fs::rename(source, destination)
}
mod protocol {
    use super::*;
    pub fn serialize<S: serde::Serializer>(
        value: &ModelProtocol,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(value.as_str())
    }
    pub fn deserialize<'de, D: serde::Deserializer<'de>>(
        deserializer: D,
    ) -> Result<ModelProtocol, D::Error> {
        match String::deserialize(deserializer)?.as_str() {
            "chat_completions" => Ok(ModelProtocol::ChatCompletions),
            "responses" => Ok(ModelProtocol::Responses),
            "gemini_generate_content" => Ok(ModelProtocol::GeminiGenerateContent),
            "anthropic_messages" => Ok(ModelProtocol::AnthropicMessages),
            _ => Err(serde::de::Error::custom("invalid model protocol")),
        }
    }
}
