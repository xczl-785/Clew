//! Short-lived Desktop bridge requests. Neither renderer input nor a peer
//! message can add a workspace root. Only the already bound main process can
//! answer an exact, still-live approval and publish the new registration.
use clew::{TurnCancellation, app_server_client::wire::PeerThreadLiveState};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};
use tokio::sync::{mpsc, oneshot};

type States = BTreeMap<String, &'static str>;
type WorkspaceReply = Result<(), &'static str>;
const WORKSPACE_APPROVAL_TIMEOUT: Duration = Duration::from_secs(120);
const STATUS_TIMEOUT: Duration = Duration::from_millis(750);
const MAX_PENDING: usize = 8;

struct WorkspaceRequest {
    source: String,
    repo: PathBuf,
    revision: u64,
    expires: tokio::time::Instant,
    cancellation: TurnCancellation,
    approved: bool,
    reply: oneshot::Sender<WorkspaceReply>,
}
impl WorkspaceRequest {
    fn valid(&self, source: &str) -> bool {
        self.source == source
            && !self.cancellation.is_cancelled()
            && self.expires > tokio::time::Instant::now()
    }
}

#[derive(Default)]
struct Requests {
    workspaces: Mutex<BTreeMap<String, WorkspaceRequest>>,
    status: Mutex<BTreeMap<String, oneshot::Sender<States>>>,
    serial: AtomicU64,
}

#[derive(Clone)]
pub(crate) struct DesktopRequests {
    pending: Arc<Requests>,
    outgoing: mpsc::Sender<Value>,
}
impl DesktopRequests {
    pub(crate) fn new(outgoing: mpsc::Sender<Value>) -> Self {
        Self {
            pending: Arc::default(),
            outgoing,
        }
    }

    pub(crate) async fn workspace(
        &self,
        id: &str,
        source: &str,
        repo: &Path,
        revision: u64,
        cancellation: &TurnCancellation,
    ) -> WorkspaceReply {
        let (reply, receiver) = oneshot::channel();
        let expires = tokio::time::Instant::now() + WORKSPACE_APPROVAL_TIMEOUT;
        {
            let mut pending = self
                .pending
                .workspaces
                .lock()
                .map_err(|_| "peer_control_unavailable")?;
            if pending.len() >= MAX_PENDING || pending.contains_key(id) {
                return Err("peer_workspace_approval_busy");
            }
            if cancellation.is_cancelled() {
                return Err("peer_dispatch_cancelled");
            }
            pending.insert(
                id.to_owned(),
                WorkspaceRequest {
                    source: source.to_owned(),
                    repo: repo.to_owned(),
                    revision,
                    cancellation: cancellation.clone(),
                    approved: false,
                    expires,
                    reply,
                },
            );
        }
        let cleanup = WorkspaceCleanup {
            requests: self.clone(),
            id: id.to_owned(),
        };
        self.outgoing.try_send(json!({
            "type":"peer_workspace_approval","request_id":id,"source_thread_id":source,"repo":repo,
        })).map_err(|_| "peer_desktop_bridge_unavailable")?;
        let answer = tokio::select! {
            biased;
            _ = cancellation.cancelled() => Err("peer_dispatch_cancelled"),
            result = receiver => result.unwrap_or(Err("peer_workspace_approval_closed")),
            _ = tokio::time::sleep_until(expires) => Err("peer_workspace_approval_timeout"),
        };
        drop(cleanup);
        answer
    }

    pub(crate) fn decide_workspace(
        &self,
        source: &str,
        id: &str,
        approve: bool,
        revision: u64,
        matches_current_path: impl FnOnce(&Path) -> bool,
    ) -> Result<Value, &'static str> {
        let mut pending = self
            .pending
            .workspaces
            .lock()
            .map_err(|_| "peer_control_unavailable")?;
        let request = pending.get_mut(id).ok_or("peer_workspace_approval_stale")?;
        if !request.valid(source) || request.approved || request.revision != revision {
            return Err("peer_workspace_approval_stale");
        }
        if !approve {
            if let Some(request) = pending.remove(id) {
                let _ = request.reply.send(Err("peer_workspace_approval_denied"));
            }
            return Ok(json!({"accepted":true}));
        }
        if !matches_current_path(&request.repo) {
            return Err("peer_workspace_changed");
        }
        request.approved = true;
        Ok(json!({"accepted":true,"repo":request.repo}))
    }

    pub(crate) fn confirm_workspace(
        &self,
        source: &str,
        id: &str,
        revision: u64,
        is_registered: impl FnOnce(&Path) -> bool,
    ) -> Result<Value, &'static str> {
        let mut pending = self
            .pending
            .workspaces
            .lock()
            .map_err(|_| "peer_control_unavailable")?;
        let request = pending.get(id).ok_or("peer_workspace_approval_stale")?;
        if !request.valid(source)
            || !request.approved
            || revision <= request.revision
            || !is_registered(&request.repo)
        {
            return Err("peer_workspace_approval_stale");
        }
        let request = pending.remove(id).expect("matched under lock");
        request
            .reply
            .send(Ok(()))
            .map_err(|_| "peer_workspace_approval_stale")?;
        Ok(json!({"accepted":true}))
    }

    pub(crate) fn clear(&self) {
        if let Ok(mut pending) = self.pending.workspaces.lock() {
            pending.clear();
        }
        if let Ok(mut pending) = self.pending.status.lock() {
            pending.clear();
        }
    }

    pub(crate) async fn query_statuses(&self) -> States {
        let serial = self.pending.serial.fetch_add(1, Ordering::Relaxed);
        let id = format!("peer-status-{serial}");
        let (reply, receiver) = oneshot::channel();
        {
            let Ok(mut pending) = self.pending.status.lock() else {
                return States::new();
            };
            if pending.len() >= MAX_PENDING {
                return States::new();
            }
            pending.insert(id.clone(), reply);
        }
        let cleanup = StatusCleanup {
            requests: self.clone(),
            id: id.clone(),
        };
        let result = if self
            .outgoing
            .try_send(json!({"type":"peer_thread_status_query","request_id":id}))
            .is_ok()
        {
            tokio::time::timeout(STATUS_TIMEOUT, receiver)
                .await
                .ok()
                .and_then(Result::ok)
        } else {
            None
        };
        drop(cleanup);
        result.unwrap_or_default()
    }

    pub(crate) fn reply_statuses(
        &self,
        id: &str,
        states: Vec<PeerThreadLiveState>,
    ) -> Result<Value, &'static str> {
        if states.len() > 32
            || states
                .iter()
                .any(|state| !crate::peer_threads::valid_id(&state.thread_id))
        {
            return Err("invalid_peer_status_reply");
        }
        let mut rows = States::new();
        for state in states {
            if rows.insert(state.thread_id, state.state.as_str()).is_some() {
                return Err("invalid_peer_status_reply");
            }
        }
        let reply = self
            .pending
            .status
            .lock()
            .map_err(|_| "peer_control_unavailable")?
            .remove(id)
            .ok_or("peer_status_request_stale")?;
        reply.send(rows).map_err(|_| "peer_status_request_stale")?;
        Ok(json!({"accepted":true}))
    }
}

struct WorkspaceCleanup {
    requests: DesktopRequests,
    id: String,
}
impl Drop for WorkspaceCleanup {
    fn drop(&mut self) {
        if let Ok(mut pending) = self.requests.pending.workspaces.lock() {
            pending.remove(&self.id);
        }
        let _ = self
            .requests
            .outgoing
            .try_send(json!({"type":"peer_workspace_approval_closed","request_id":self.id}));
    }
}
struct StatusCleanup {
    requests: DesktopRequests,
    id: String,
}
impl Drop for StatusCleanup {
    fn drop(&mut self) {
        if let Ok(mut pending) = self.requests.pending.status.lock() {
            pending.remove(&self.id);
        }
    }
}
