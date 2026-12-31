use super::*;
use std::collections::BTreeMap;
use std::io::Write;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct VerifyConfig {
    pub enabled: bool,
    pub commands: Vec<CheckCommand>,
    pub max_retries: usize,
    pub review: bool,
    pub review_max_retries: usize,
}
impl Default for VerifyConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            commands: vec![],
            max_retries: 2,
            review: false,
            review_max_retries: 1,
        }
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CheckCommand {
    pub command: String,
    #[serde(default = "timeout")]
    pub timeout: u64,
}
fn timeout() -> u64 {
    300
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VerifySource {
    pub layer: String,
    pub path: String,
    pub content: String,
    pub hash: String,
    pub exists: bool,
    pub trusted: bool,
    pub problem: Option<String>,
}
#[derive(Default, Serialize, Deserialize)]
struct SavedState {
    #[serde(default)]
    trust: BTreeMap<String, String>,
    #[serde(default)]
    sessions: BTreeMap<String, SessionChoice>,
}
#[derive(Default, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionChoice {
    pub enabled: Option<bool>,
    pub review: Option<bool>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum VerifyAction {
    Trust {
        layer: String,
        hash: String,
    },
    Revoke {
        layer: String,
    },
    Save {
        layer: String,
        content: String,
        hash: String,
    },
    Session {
        enabled: Option<bool>,
        review: Option<bool>,
    },
}
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VerifyView {
    pub sources: Vec<VerifySource>,
    pub config: VerifyConfig,
    pub suggestions: Vec<CheckCommand>,
    pub evidence: Vec<serde_json::Value>,
}
pub(super) fn digest(bytes: &[u8]) -> String {
    ring::digest::digest(&ring::digest::SHA256, bytes)
        .as_ref()
        .iter()
        .map(|v| format!("{v:02x}"))
        .collect()
}
fn atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let dir = path.parent().ok_or("verification_path_invalid")?;
    fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let mut f = tempfile::NamedTempFile::new_in(dir).map_err(|e| e.to_string())?;
    f.write_all(bytes)
        .and_then(|_| f.as_file().sync_all())
        .map_err(|e| e.to_string())?;
    let temp = f.into_temp_path();
    crate::state_files::replace(&temp, path).map_err(|e| e.to_string())
}
impl Verification {
    fn state_path(&self) -> PathBuf {
        self.root.path().join("verify-state.json")
    }
    fn state(&self) -> Result<SavedState, String> {
        match fs::read(self.state_path()) {
            Ok(b) => serde_json::from_slice(&b).map_err(|_| "verification_state_invalid".into()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(SavedState::default()),
            Err(e) => Err(e.to_string()),
        }
    }
    pub fn sources(&self) -> Vec<VerifySource> {
        let state = self.state();
        [
            ("global", self.root.path().join("verify.json")),
            ("project", self.workspace.join(".clew/verify.json")),
        ]
        .into_iter()
        .map(|(layer, path)| {
            let content = fs::read_to_string(&path);
            let exists = !matches!(&content,Err(e) if e.kind()==std::io::ErrorKind::NotFound);
            let mut problem = content
                .as_ref()
                .err()
                .filter(|_| exists)
                .map(|e| e.to_string());
            let content = content.unwrap_or_default();
            let hash = digest(content.as_bytes());
            if exists && problem.is_none() {
                if let Err(e) = serde_json::from_str::<VerifyConfig>(&content) {
                    problem = Some(e.to_string());
                }
            }
            if state.is_err() {
                problem = Some("verification_state_invalid".into());
            }
            VerifySource {
                layer: layer.into(),
                path: path.to_string_lossy().into_owned(),
                content,
                hash: hash.clone(),
                exists,
                trusted: layer == "global"
                    || state
                        .as_ref()
                        .ok()
                        .and_then(|s| s.trust.get(&path.to_string_lossy().into_owned()))
                        .is_some_and(|h| h == &hash),
                problem,
            }
        })
        .collect()
    }
    pub fn config(&self) -> VerifyConfig {
        let mut result = VerifyConfig::default();
        for s in self.sources() {
            if s.exists && s.trusted && s.problem.is_none() {
                // The source was validated as VerifyConfig and (for projects)
                // trusted by its exact content hash. Overlay only supplied fields.
                // Omitted fields keep the prior layer; explicit false/[] still win.
                if let (
                    Ok(serde_json::Value::Object(mut merged)),
                    Ok(serde_json::Value::Object(fields)),
                ) = (
                    serde_json::to_value(&result),
                    serde_json::from_str(&s.content),
                ) {
                    merged.extend(fields);
                    if let Ok(config) = serde_json::from_value(serde_json::Value::Object(merged)) {
                        result = config;
                    }
                }
            }
        }
        if let Some(s) = self
            .state()
            .ok()
            .and_then(|s| s.sessions.get(&self.session_key()).cloned())
        {
            if let Some(v) = s.enabled {
                result.enabled = v;
            }
            if let Some(v) = s.review {
                result.review = v;
            }
        }
        result.max_retries = result.max_retries.max(1);
        result.review_max_retries = result.review_max_retries.max(1);
        result
    }
    fn session_key(&self) -> String {
        format!("{}:{}", self.workspace.display(), self.thread)
    }
    pub fn view(&self) -> VerifyView {
        let suggestions = [
            ("Cargo.toml", "cargo check --locked"),
            ("package.json", "npm test"),
            ("pyproject.toml", "python -m pytest"),
        ]
        .into_iter()
        .filter(|(p, _)| self.workspace.join(p).is_file())
        .map(|(_, c)| CheckCommand {
            command: c.into(),
            timeout: 300,
        })
        .collect();
        VerifyView {
            sources: self.sources(),
            config: self.config(),
            suggestions,
            evidence: self.read_evidence(),
        }
    }
    pub fn change(&self, action: VerifyAction) -> Result<VerifyView, String> {
        fs::create_dir_all(self.root.path()).map_err(|e| e.to_string())?;
        let state_path = self.state_path();
        let _lock = crate::thread_store::acquire_thread_lock(&state_path).map_err(|_| "busy")?;
        let mut state = self.state()?;
        match action {
            VerifyAction::Session { enabled, review } => {
                let entry = state.sessions.entry(self.session_key()).or_default();
                if enabled.is_some() {
                    entry.enabled = enabled;
                }
                if review.is_some() {
                    entry.review = review;
                }
            }
            other => {
                let layer = match &other {
                    VerifyAction::Trust { layer, .. }
                    | VerifyAction::Revoke { layer }
                    | VerifyAction::Save { layer, .. } => layer,
                    _ => unreachable!(),
                };
                let source = self
                    .sources()
                    .into_iter()
                    .find(|s| &s.layer == layer)
                    .ok_or("verification_unknown_layer")?;
                match other {
                    VerifyAction::Trust { hash, .. } => {
                        if !source.exists || source.problem.is_some() || source.hash != hash {
                            return Err("version_conflict".into());
                        }
                        state.trust.insert(source.path, hash);
                    }
                    VerifyAction::Revoke { .. } => {
                        state.trust.remove(&source.path);
                    }
                    VerifyAction::Save { content, hash, .. } => {
                        if source.hash != hash {
                            return Err("version_conflict".into());
                        }
                        serde_json::from_str::<VerifyConfig>(&content)
                            .map_err(|e| e.to_string())?;
                        atomic(Path::new(&source.path), content.as_bytes())?;
                    }
                    _ => unreachable!(),
                }
            }
        }
        atomic(
            &state_path,
            &serde_json::to_vec_pretty(&state).map_err(|e| e.to_string())?,
        )?;
        Ok(self.view())
    }
}
