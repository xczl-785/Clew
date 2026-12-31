//! Opt-in delivery checks. Configuration trust never expands command permissions.
mod config;
mod review;
use crate::local_data_root::LocalDataRoot;
pub use config::*;
pub use review::{DiffReviewer, ProductionDiffReviewer, ReviewDecision};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};
static EVIDENCE_SEQUENCE: AtomicU64 = AtomicU64::new(0);

fn evidence_stamp_at(nanos: u128) -> String {
    let sequence = EVIDENCE_SEQUENCE.fetch_add(1, Ordering::Relaxed);
    format!("{nanos:039}-{:010}-{sequence:020}", std::process::id())
}

fn evidence_stamp() -> Result<String, String> {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|e| e.to_string())?
        .as_nanos();
    Ok(evidence_stamp_at(nanos))
}

#[derive(Clone)]
pub struct Verification {
    root: LocalDataRoot,
    workspace: PathBuf,
    thread: String,
    pub reviewer: Option<Arc<dyn DiffReviewer>>,
}
impl Verification {
    pub fn new(
        root: LocalDataRoot,
        workspace: impl Into<PathBuf>,
        thread: impl Into<String>,
    ) -> Self {
        let workspace = workspace.into();
        let workspace = fs::canonicalize(&workspace).unwrap_or(workspace);
        Self {
            root,
            workspace,
            thread: thread.into(),
            reviewer: None,
        }
    }
    pub fn with_reviewer(mut self, reviewer: Arc<dyn DiffReviewer>) -> Self {
        self.reviewer = Some(reviewer);
        self
    }
    pub fn workspace(&self) -> &Path {
        &self.workspace
    }
    fn evidence_dir(&self) -> PathBuf {
        self.root
            .path()
            .join("verification")
            .join(config::digest(self.session_key_bytes().as_bytes()))
    }
    fn session_key_bytes(&self) -> String {
        format!("{}:{}", self.workspace.display(), self.thread)
    }
    pub(crate) fn output_files(&self) -> Result<(PathBuf, PathBuf), String> {
        let dir = self.evidence_dir();
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let stamp = evidence_stamp()?;
        Ok((
            dir.join(format!("{stamp}-stdout.log")),
            dir.join(format!("{stamp}-stderr.log")),
        ))
    }
    pub fn save_evidence(
        &self,
        turn: u64,
        attempt: usize,
        report: &serde_json::Value,
    ) -> Result<PathBuf, String> {
        let dir = self.evidence_dir();
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let stamp = evidence_stamp()?;
        let path = dir.join(format!("{stamp}-{turn:020}-{attempt:04}.json"));
        use std::io::Write;
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
            .map_err(|e| e.to_string())?;
        file.write_all(&serde_json::to_vec_pretty(report).map_err(|e| e.to_string())?)
            .and_then(|_| file.sync_all())
            .map_err(|e| e.to_string())?;
        Ok(path)
    }
    fn read_evidence(&self) -> Vec<serde_json::Value> {
        let mut paths: Vec<_> = fs::read_dir(self.evidence_dir())
            .into_iter()
            .flatten()
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|x| x == "json"))
            .collect();
        paths.sort();
        paths.reverse();
        paths
            .into_iter()
            .take(20)
            .filter_map(|p| serde_json::from_slice(&fs::read(p).ok()?).ok())
            .collect()
    }
}
#[cfg(test)]
mod tests;
