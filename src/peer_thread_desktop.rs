//! Desktop bridge requests scoped to a live host connection. Neither renderer input nor a peer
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

type States = BTreeMap<String, PeerThreadLiveState>;
type WorkspaceReply = Result<(), &'static str>;
const STATUS_TIMEOUT: Duration = Duration::from_millis(750);
const MAX_PENDING: usize = 8;

struct WorkspaceRequest {
    source: String,
    repo: PathBuf,
    cancellation: TurnCancellation,
    approved_revision: Option<u64>,
    reply: oneshot::Sender<WorkspaceReply>,
}
impl WorkspaceRequest {
    fn valid(&self, source: &str) -> bool {
        self.source == source && !self.cancellation.is_cancelled()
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
        cancellation: &TurnCancellation,
    ) -> WorkspaceReply {
        let (reply, receiver) = oneshot::channel();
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
                    cancellation: cancellation.clone(),
                    approved_revision: None,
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
        // Human response and registration are both lifecycle-bound, not timed.
        let answer = tokio::select! {
            biased;
            _ = cancellation.cancelled() => Err("peer_dispatch_cancelled"),
            _ = self.outgoing.closed() => Err("peer_workspace_approval_closed"),
            result = receiver => result.unwrap_or(Err("peer_workspace_approval_closed")),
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
        if !request.valid(source) {
            return Err("peer_workspace_approval_stale");
        }
        if !approve {
            if let Some(request) = pending.remove(id) {
                let reason = if request.approved_revision.is_some() {
                    "peer_workspace_registration_unconfirmed"
                } else {
                    "peer_workspace_approval_denied"
                };
                let _ = request.reply.send(Err(reason));
            }
            return Ok(json!({"accepted":true}));
        }
        if request.approved_revision.is_some() {
            return Err("peer_workspace_approval_stale");
        }
        if !matches_current_path(&request.repo) {
            return Err("peer_workspace_changed");
        }
        // Unrelated registry changes cannot expire an unanswered request.
        // The exact human approval establishes the registration fence now.
        request.approved_revision = Some(revision);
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
            || request
                .approved_revision
                .is_none_or(|approved| revision <= approved)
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

    pub(crate) async fn query_statuses(&self, target_thread_id: Option<&str>) -> States {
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
        let mut signal = json!({"type":"peer_thread_status_query","request_id":id});
        if let Some(thread_id) = target_thread_id {
            signal["target_thread_id"] = json!(thread_id);
        }
        let result = if self.outgoing.try_send(signal).is_ok() {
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
            if rows.insert(state.thread_id.clone(), state).is_some() {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn workspace_waits_for_both_explicit_decision_and_registration_without_a_clock() {
        let (outgoing, mut events) = mpsc::channel(8);
        let requests = DesktopRequests::new(outgoing);
        let worker = requests.clone();
        let waiting = tokio::spawn(async move {
            worker
                .workspace(
                    "d",
                    "source",
                    Path::new("/outside"),
                    &TurnCancellation::new(),
                )
                .await
        });
        assert_eq!(
            events.recv().await.unwrap()["type"],
            "peer_workspace_approval"
        );
        tokio::time::advance(Duration::from_secs(121)).await;
        tokio::task::yield_now().await;
        assert!(
            !waiting.is_finished(),
            "an unanswered human decision must not expire"
        );
        assert_eq!(
            requests.confirm_workspace("source", "d", 2, |_| true),
            Err("peer_workspace_approval_stale"),
            "registration does not substitute for a human decision"
        );
        assert_eq!(
            requests.decide_workspace("source", "d", true, 1, |repo| repo == Path::new("/outside")),
            Ok(json!({"accepted":true,"repo":"/outside"}))
        );
        tokio::time::advance(Duration::from_secs(121)).await;
        tokio::task::yield_now().await;
        assert!(
            !waiting.is_finished(),
            "the decision is not yet a registration receipt"
        );
        assert_eq!(
            requests.confirm_workspace("source", "d", 2, |repo| repo == Path::new("/outside")),
            Ok(json!({"accepted":true}))
        );
        assert_eq!(waiting.await.unwrap(), Ok(()));
        assert_eq!(
            events.recv().await.unwrap()["type"],
            "peer_workspace_approval_closed"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn unrelated_registry_updates_do_not_make_a_pending_card_undecidable() {
        let (outgoing, mut events) = mpsc::channel(8);
        let requests = DesktopRequests::new(outgoing);
        let worker = requests.clone();
        let waiting = tokio::spawn(async move {
            worker
                .workspace(
                    "d",
                    "source",
                    Path::new("/outside"),
                    &TurnCancellation::new(),
                )
                .await
        });
        assert_eq!(events.recv().await.unwrap()["request_id"], "d");
        // Current registry advanced while the human was deciding. Neither a
        // foreign response nor an invalid path can take the approval.
        assert_eq!(
            requests.decide_workspace("foreign", "d", true, 2, |_| panic!("foreign scope")),
            Err("peer_workspace_approval_stale")
        );
        assert_eq!(
            requests.decide_workspace("source", "d", true, 2, |_| false),
            Err("peer_workspace_changed")
        );
        assert_eq!(
            requests.decide_workspace("source", "d", true, 2, |repo| repo == Path::new("/outside")),
            Ok(json!({"accepted":true,"repo":"/outside"}))
        );
        assert_eq!(
            requests.decide_workspace("source", "d", true, 3, |_| panic!("already approved")),
            Err("peer_workspace_approval_stale")
        );
        assert_eq!(
            requests.confirm_workspace("source", "d", 2, |_| true),
            Err("peer_workspace_approval_stale"),
            "publication must follow this exact approval"
        );
        assert_eq!(
            requests.confirm_workspace("source", "d", 3, |_| false),
            Err("peer_workspace_approval_stale"),
            "a later revision without the exact registration is not enough"
        );
        assert_eq!(
            requests.confirm_workspace("source", "d", 3, |repo| repo == Path::new("/outside")),
            Ok(json!({"accepted":true}))
        );
        assert_eq!(waiting.await.unwrap(), Ok(()));
    }

    #[tokio::test(start_paused = true)]
    async fn workspace_ends_on_stop_disable_denial_or_connection_loss() {
        for action in ["stop", "disable", "deny", "disconnect"] {
            let (outgoing, mut events) = mpsc::channel(8);
            let requests = DesktopRequests::new(outgoing);
            let worker = requests.clone();
            let cancellation = TurnCancellation::new();
            let token = cancellation.clone();
            let waiting = tokio::spawn(async move {
                worker
                    .workspace("d", "source", Path::new("/outside"), &token)
                    .await
            });
            assert_eq!(events.recv().await.unwrap()["request_id"], "d");
            let expected = match action {
                "stop" => {
                    cancellation.cancel();
                    "peer_dispatch_cancelled"
                }
                "disable" => {
                    requests.clear();
                    "peer_workspace_approval_closed"
                }
                "deny" => {
                    assert_eq!(
                        requests.decide_workspace("source", "d", false, 3, |_| panic!(
                            "denial cannot register"
                        )),
                        Ok(json!({"accepted":true}))
                    );
                    "peer_workspace_approval_denied"
                }
                "disconnect" => {
                    events.close();
                    "peer_workspace_approval_closed"
                }
                _ => unreachable!(),
            };
            assert_eq!(waiting.await.unwrap(), Err(expected), "{action}");
            assert_eq!(
                requests.decide_workspace("source", "d", true, 1, |_| true),
                Err("peer_workspace_approval_stale"),
                "{action} must revoke the exact decision"
            );
            if action != "disconnect" {
                assert_eq!(
                    events.recv().await.unwrap()["type"],
                    "peer_workspace_approval_closed"
                );
            }
        }
    }

    #[tokio::test(start_paused = true)]
    async fn accepted_approval_can_be_cancelled_if_exact_registration_does_not_complete() {
        let (outgoing, mut events) = mpsc::channel(8);
        let requests = DesktopRequests::new(outgoing);
        let worker = requests.clone();
        let waiting = tokio::spawn(async move {
            worker
                .workspace(
                    "d",
                    "source",
                    Path::new("/outside"),
                    &TurnCancellation::new(),
                )
                .await
        });
        assert_eq!(events.recv().await.unwrap()["request_id"], "d");
        assert_eq!(
            requests.decide_workspace("source", "d", true, 2, |_| true),
            Ok(json!({"accepted":true,"repo":"/outside"}))
        );
        assert_eq!(
            requests.decide_workspace("foreign", "d", false, 3, |_| panic!("foreign cancellation")),
            Err("peer_workspace_approval_stale")
        );
        assert_eq!(
            requests.decide_workspace("source", "d", false, 3, |_| panic!(
                "cancellation must not register"
            )),
            Ok(json!({"accepted":true}))
        );
        assert_eq!(
            waiting.await.unwrap(),
            Err("peer_workspace_registration_unconfirmed")
        );
        assert_eq!(
            events.recv().await.unwrap()["type"],
            "peer_workspace_approval_closed"
        );
        assert_eq!(
            requests.confirm_workspace("source", "d", 4, |_| true),
            Err("peer_workspace_approval_stale")
        );
    }
}
