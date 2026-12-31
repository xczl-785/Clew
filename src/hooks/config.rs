use super::*;
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, fs, io::Read, path::Path};

pub const MAX_CONFIG_BYTES: u64 = 1024 * 1024;
#[derive(Clone, Debug, Deserialize)]
pub struct HookCommand {
    #[serde(default = "command_type", rename = "type")]
    pub kind: String,
    pub command: String,
    #[serde(default = "default_timeout")]
    pub timeout: u64,
    #[serde(default, rename = "async")]
    pub asynchronous: bool,
}
fn command_type() -> String {
    "command".into()
}
fn default_timeout() -> u64 {
    600
}
#[derive(Clone, Debug, Deserialize)]
pub struct HookGroup {
    #[serde(default)]
    pub matcher: String,
    pub hooks: Vec<HookCommand>,
}
#[derive(Default, Deserialize)]
pub struct Config {
    #[serde(default)]
    pub hooks: BTreeMap<String, Vec<HookGroup>>,
    #[serde(default, rename = "stopHookMaxRetries")]
    pub stop_limit: Option<usize>,
    #[serde(default, rename = "asyncLimit")]
    pub async_limit: Option<usize>,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct SavedSource {
    trusted_hash: Option<String>,
    #[serde(default)]
    disabled: bool,
}
#[derive(Default, Serialize, Deserialize)]
struct State {
    #[serde(default)]
    sources: BTreeMap<String, SavedSource>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HookSource {
    pub layer: String,
    pub path: String,
    pub hash: String,
    pub content: String,
    pub exists: bool,
    pub trusted: bool,
    pub enabled: bool,
    pub problem: Option<String>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum HookAction {
    Trust { layer: String, hash: String },
    Revoke { layer: String },
    Enable { layer: String, enabled: bool },
}
fn digest(bytes: &[u8]) -> String {
    ring::digest::digest(&ring::digest::SHA256, bytes)
        .as_ref()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}
fn read(path: &Path) -> Result<Option<Vec<u8>>, &'static str> {
    let file = match fs::File::open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err("hooks_unreadable"),
    };
    if !file.metadata().map_err(|_| "hooks_unreadable")?.is_file() {
        return Err("hooks_not_regular");
    }
    let mut bytes = Vec::new();
    file.take(MAX_CONFIG_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| "hooks_unreadable")?;
    if bytes.len() as u64 > MAX_CONFIG_BYTES {
        return Err("hooks_file_too_large");
    }
    Ok(Some(bytes))
}
impl HookManager {
    fn state_path(&self) -> std::path::PathBuf {
        self.inner.root.path().join("hooks-state.json")
    }
    fn saved_state(&self) -> Result<State, &'static str> {
        match read(&self.state_path())? {
            Some(bytes) => serde_json::from_slice(&bytes).map_err(|_| "hooks_state_invalid"),
            None => Ok(State::default()),
        }
    }
    pub fn sources(&self) -> Vec<HookSource> {
        let state = self.saved_state();
        [
            ("global", self.inner.root.path().join("hooks.json")),
            ("project", self.inner.workspace.join(".clew/hooks.json")),
            ("local", self.inner.workspace.join(".clew/hooks.local.json")),
        ]
        .into_iter()
        .map(|(layer, path)| {
            let key = path.to_string_lossy().into_owned();
            let saved = state
                .as_ref()
                .ok()
                .and_then(|state| state.sources.get(&key));
            let bytes = read(&path);
            let exists = !matches!(bytes, Ok(None));
            let hash = bytes
                .as_ref()
                .ok()
                .and_then(|bytes| bytes.as_ref())
                .map(|bytes| digest(bytes))
                .unwrap_or_default();
            let mut problem = bytes.as_ref().err().map(|e| e.to_string());
            let content = bytes
                .ok()
                .flatten()
                .and_then(|bytes| {
                    String::from_utf8(bytes)
                        .map_err(|_| {
                            problem = Some("hooks_invalid_utf8".into());
                        })
                        .ok()
                })
                .unwrap_or_default();
            if exists && problem.is_none() && serde_json::from_str::<Config>(&content).is_err() {
                problem = Some("hooks_invalid_json".into());
            }
            if problem.is_none() {
                problem = state.as_ref().err().map(|e| e.to_string());
            }
            HookSource {
                layer: layer.into(),
                path: key,
                hash: hash.clone(),
                content,
                exists,
                trusted: layer == "global"
                    || saved.is_some_and(|s| s.trusted_hash.as_deref() == Some(&hash)),
                enabled: !saved.is_some_and(|s| s.disabled),
                problem,
            }
        })
        .collect()
    }
    pub fn change(&self, action: HookAction) -> Result<Vec<HookSource>, &'static str> {
        let layer = match &action {
            HookAction::Trust { layer, .. }
            | HookAction::Revoke { layer }
            | HookAction::Enable { layer, .. } => layer,
        };
        let root = self.inner.root.path();
        fs::create_dir_all(root).map_err(|_| "hooks_write_failed")?;
        let path = self.state_path();
        if fs::symlink_metadata(&path).is_ok_and(|m| !m.is_file() || m.file_type().is_symlink()) {
            return Err("hooks_state_not_regular");
        }
        let _lock = crate::thread_store::acquire_thread_lock(&path).map_err(|_| "busy")?;
        let source = self
            .sources()
            .into_iter()
            .find(|s| &s.layer == layer)
            .ok_or("hooks_unknown_layer")?;
        let mut state = self.saved_state()?;
        let entry = state.sources.entry(source.path.clone()).or_default();
        match action {
            HookAction::Trust { hash, .. } => {
                if !source.exists || source.problem.is_some() || source.hash != hash {
                    return Err("version_conflict");
                }
                entry.trusted_hash = Some(hash);
            }
            HookAction::Revoke { .. } => entry.trusted_hash = None,
            HookAction::Enable { enabled, .. } => entry.disabled = !enabled,
        }
        let mut file = tempfile::NamedTempFile::new_in(root).map_err(|_| "hooks_write_failed")?;
        use std::io::Write;
        file.write_all(&serde_json::to_vec_pretty(&state).map_err(|_| "hooks_write_failed")?)
            .map_err(|_| "hooks_write_failed")?;
        file.as_file()
            .sync_all()
            .map_err(|_| "hooks_write_failed")?;
        crate::state_files::replace(file.path(), &path).map_err(|_| "hooks_write_failed")?;
        Ok(self.sources())
    }
    pub(crate) fn has_user_prompt_hooks(&self) -> bool {
        self.sources()
            .into_iter()
            .filter(|s| s.exists && s.trusted && s.enabled && s.problem.is_none())
            .filter_map(|s| serde_json::from_str::<Config>(&s.content).ok())
            .any(|c| {
                c.hooks
                    .get("UserPromptSubmit")
                    .is_some_and(|groups| !groups.is_empty())
            })
    }
    pub fn stop_limit(&self) -> usize {
        self.sources()
            .into_iter()
            .filter(|s| s.exists && s.trusted && s.enabled && s.problem.is_none())
            .filter_map(|s| serde_json::from_str::<Config>(&s.content).ok())
            .filter_map(|c| c.stop_limit)
            .last()
            .unwrap_or(5)
            .max(2)
    }
}
