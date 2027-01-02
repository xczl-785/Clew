use super::*;
use crate::approvals::ApprovalBroker;

pub type McpConfigSource = Arc<dyn Fn() -> Result<McpConfig, McpError> + Send + Sync>;
pub type McpRuntimeView = Arc<dyn Fn() -> McpRuntimeStatus + Send + Sync>;

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum McpRuntimeStatus {
    Inactive,
    Pending,
    Refreshing,
    Ready,
    Partial {
        #[serde(rename = "serverErrors")]
        server_errors: BTreeMap<String, &'static str>,
    },
    Failed {
        code: &'static str,
    },
}

#[derive(Default)]
pub(super) struct LiveState {
    pub(super) endpoints: Vec<Endpoint>,
    // A candidate discovers only changed services, within the remaining shared budget.
    pub(super) reserved_tools: BTreeMap<String, McpToolSnapshot>,
    pub(super) blocked_stdio: BTreeSet<String>,
    pub(super) pinned: Option<McpConfig>,
    revision: Option<Result<McpConfig, McpError>>,
    refreshing: bool,
    candidate: Option<McpSession>,
    retiring: Vec<(Option<String>, Arc<Connection>)>,
}

impl LiveState {
    pub(super) fn extend_owned_connections(&self, connections: &mut Vec<Arc<Connection>>) {
        connections.extend(
            self.retiring
                .iter()
                .map(|(_, connection)| connection.clone()),
        );
        if let Some(candidate) = &self.candidate {
            connections.extend(
                candidate
                    .0
                    .state
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .connections
                    .values()
                    .cloned(),
            );
        }
    }

    pub(super) fn close(&self, allow_network: bool) {
        if let Some(candidate) = &self.candidate {
            candidate.terminate(allow_network);
        }
        for (_, connection) in &self.retiring {
            connection.close(true, allow_network);
        }
    }

    fn retire_candidate(&mut self, allow_network: bool) {
        let Some(candidate) = self.candidate.take() else {
            return;
        };
        candidate.terminate(allow_network);
        let mut state = candidate
            .0
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        self.blocked_stdio.append(&mut state.live.blocked_stdio);
        for (id, connection) in std::mem::take(&mut state.connections) {
            let target = candidate
                .0
                .endpoints
                .iter()
                .find(|endpoint| endpoint.id == id)
                .and_then(|endpoint| endpoint.stdio_identity());
            self.retiring.push((target, connection));
        }
    }
}

/// An abandoned Turn leaves its workers owned but never reports a candidate as
/// live. The next preparation or Session shutdown settles those workers.
struct Refreshing<'a>(&'a Inner);

impl Drop for Refreshing<'_> {
    fn drop(&mut self) {
        self.0
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .live
            .refreshing = false;
    }
}

impl McpSession {
    /// Recheck exact saved admission against the adopted transport without
    /// changing publication, reconnecting or granting any new binding. A
    /// missing tool name refers only to an existing resource operation.
    pub(crate) fn check_saved_binding(
        &self,
        source: &McpConfigSource,
        server: &str,
        tool: Option<&str>,
    ) -> Result<(), McpError> {
        let stale = if tool.is_some() {
            McpError::StaleTool
        } else {
            McpError::StaleResource
        };
        let saved = source()?;
        let desired = saved
            .servers
            .get(server)
            .filter(|config| config.enabled)
            .ok_or(stale)?
            .endpoint(server)?;
        let still_enabled = match tool {
            Some(tool) => desired.includes_tool(tool),
            None => desired.allow_resources,
        };
        let state = self
            .0
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let same_target = state.live.endpoints.iter().any(|endpoint| {
            endpoint.id == server
                && endpoint.target == desired.target
                && endpoint.trust_read_only_hints == desired.trust_read_only_hints
        });
        if still_enabled && same_target {
            Ok(())
        } else {
            Err(stale)
        }
    }

    pub(crate) fn remember_initial_config(&self, config: McpConfig) {
        let mut state = self
            .0
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        state.live.pinned = Some(config.clone());
        state.live.revision = Some(Ok(config));
    }

    pub(crate) async fn load_pinned_catalog(
        &self,
        source: &McpConfigSource,
        broker: &ApprovalBroker,
        version: u64,
        cancellation: &TurnCancellation,
    ) {
        let pinned = {
            let state = self
                .0
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if state.result.is_some()
                && state.live.revision.is_some()
                && state.live.candidate.is_none()
                && state.live.retiring.is_empty()
            {
                None
            } else {
                state.live.pinned.clone()
            }
        };
        if let Some(config) = pinned {
            self.reload_matching(source, Some(&config), broker, version, cancellation)
                .await;
        } else {
            self.retire_stale_auth_connections().await;
        }
    }

    pub(crate) fn runtime_status(&self, source: &McpConfigSource) -> McpRuntimeStatus {
        let saved = source();
        let state = self
            .0
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if state.live.refreshing {
            return McpRuntimeStatus::Refreshing;
        }
        match saved {
            Err(error) => McpRuntimeStatus::Failed { code: error.code() },
            Ok(_)
                if state.result == Some(Err(McpError::CleanupUnconfirmed))
                    && state.live.revision.as_ref() == Some(&saved) =>
            {
                McpRuntimeStatus::Failed {
                    code: McpError::CleanupUnconfirmed.code(),
                }
            }
            Ok(ref config)
                if state.live.endpoints.is_empty()
                    && config
                        .servers
                        .iter()
                        .any(|(id, row)| row.endpoint(id).is_err()) =>
            {
                McpRuntimeStatus::Failed {
                    code: McpError::InvalidConfig.code(),
                }
            }
            Ok(ref config) if !config.has_enabled_servers() && state.live.endpoints.is_empty() => {
                McpRuntimeStatus::Inactive
            }
            Ok(_) if state.live.revision.as_ref() != Some(&saved) => McpRuntimeStatus::Pending,
            Ok(_) if state.result.is_none() => McpRuntimeStatus::Pending,
            Ok(_)
                if state
                    .connections
                    .values()
                    .any(|c| c.catalog().is_some_and(|catalog| catalog.dirty())) =>
            {
                McpRuntimeStatus::Pending
            }
            Ok(_) if !state.connections.values().any(|c| c.is_open()) => McpRuntimeStatus::Failed {
                code: state
                    .result
                    .and_then(Result::err)
                    .unwrap_or(McpError::Unavailable)
                    .code(),
            },
            Ok(ref config) => {
                let mut server_errors: BTreeMap<_, _> = config
                    .servers
                    .iter()
                    .filter(|(id, row)| row.endpoint(id).is_err())
                    .map(|(id, _)| (id.clone(), McpError::InvalidConfig.code()))
                    .collect();
                for endpoint in &state.live.endpoints {
                    let id = &endpoint.id;
                    if let Some(error) = state.server_errors.get(id) {
                        server_errors.insert(id.clone(), error.code());
                    } else if !state.connections.get(id).is_some_and(|c| c.is_open()) {
                        server_errors.insert(id.clone(), McpError::Unavailable.code());
                    }
                }
                if server_errors.is_empty() {
                    McpRuntimeStatus::Ready
                } else {
                    McpRuntimeStatus::Partial { server_errors }
                }
            }
        }
    }

    /// Retire transport state when the same owning Thread loses MCP admission.
    /// The bound configuration can be used again after eligibility returns.
    pub(crate) fn suspend_reload(&self) {
        let mut state = self
            .0
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        retire_changed(&mut state, &[], false);
        state.live.retire_candidate(false);
        state.live.close(false);
        state.live.revision = None;
        state.result = None;
    }

    pub(crate) async fn reload(
        &self,
        source: &McpConfigSource,
        broker: &ApprovalBroker,
        version: u64,
        cancellation: &TurnCancellation,
    ) {
        self.reload_matching(source, None, broker, version, cancellation)
            .await;
    }

    async fn reload_matching(
        &self,
        source: &McpConfigSource,
        expected: Option<&McpConfig>,
        broker: &ApprovalBroker,
        version: u64,
        cancellation: &TurnCancellation,
    ) {
        let operation = self.0.operation.write();
        let _operation = tokio::select! {
            biased;
            _ = self.0.stopped.cancelled() => return,
            _ = cancellation.cancelled() => return,
            guard = operation => guard,
        };
        let eligible = || {
            broker.mode_snapshot().1 == version
                && !cancellation.is_cancelled()
                && !self.0.stopped.is_cancelled()
        };
        if !eligible() {
            return;
        }
        let saved = source();
        if expected.is_some_and(|config| saved.as_ref().ok() != Some(config)) {
            return;
        }
        let unchanged = {
            let state = self
                .0
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            state.result.is_some()
                && state.live.revision.as_ref() == Some(&saved)
                && state.live.candidate.is_none()
                && state.live.retiring.is_empty()
        };
        if unchanged {
            self.retire_stale_auth_connections().await;
            let state = self
                .0
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if state
                .live
                .endpoints
                .iter()
                .all(|endpoint| keep_endpoint(&state, endpoint))
            {
                return;
            }
        }

        // Invalid top-level configuration is not a request to remove working servers.
        if saved.is_err() {
            return;
        }
        let endpoints = saved
            .as_ref()
            .map_err(|error| *error)
            .and_then(McpConfig::endpoints);
        let mut desired = endpoints.as_ref().map_or_else(|_| Vec::new(), Clone::clone);
        // Preserve the last good binding of a malformed row; explicit disable/remove still retires it.
        if let Ok(config) = &saved {
            let state = self
                .0
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            for endpoint in &state.live.endpoints {
                if config
                    .servers
                    .get(&endpoint.id)
                    .is_some_and(|row| row.endpoint(&endpoint.id).is_err())
                {
                    desired.push(endpoint.clone());
                }
            }
        }
        let mut failure = endpoints.as_ref().err().copied();
        {
            let mut state = self
                .0
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            state.live.refreshing = true;
            state.live.revision = None;
            let network = broker.mode_snapshot().1 == version;
            state.live.retire_candidate(network);
            retire_changed(&mut state, &desired, network);
        }
        let _refreshing = Refreshing(&self.0);
        let cleanup_unconfirmed = self.settle_retiring().await;
        if !eligible() || source() != saved {
            return;
        }

        let candidate = {
            let mut state = self
                .0
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let new_endpoints: Vec<_> = desired
                .iter()
                .filter(|endpoint| !keep_endpoint(&state, endpoint))
                .cloned()
                .collect();
            if new_endpoints.is_empty() {
                None
            } else {
                let owner = McpSession::with_endpoints(
                    new_endpoints,
                    self.0.permissions.clone(),
                    self.0.auth.clone(),
                );
                {
                    let mut candidate = owner
                        .0
                        .state
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    // Only unchanged but invalidated connections survive retire_changed.
                    // Withdraw their old tickets before the candidate clears the dirty flag.
                    for endpoint in &owner.0.endpoints {
                        if let Some(connection) = state.connections.remove(&endpoint.id) {
                            state
                                .tools
                                .retain(|_, tool| tool.server_id() != endpoint.id);
                            state.resources.remove(&endpoint.id);
                            state.server_errors.remove(&endpoint.id);
                            candidate
                                .connections
                                .insert(endpoint.id.clone(), connection);
                        }
                    }
                    candidate.live.blocked_stdio = state.live.blocked_stdio.clone();
                    candidate.live.reserved_tools = state.tools.clone();
                }
                state.live.candidate = Some(owner.clone());
                Some(owner)
            }
        };
        if let Some(candidate) = &candidate {
            let stop_discovery = TurnCancellation::new();
            let discovery = candidate.discover(&stop_discovery);
            tokio::pin!(discovery);
            let result = tokio::select! {
                biased;
                _ = self.0.stopped.cancelled() => {
                    stop_discovery.cancel();
                    discovery.await
                }
                _ = broker.policy_changed_since(version) => {
                    candidate.revoke();
                    stop_discovery.cancel();
                    discovery.await
                }
                _ = cancellation.cancelled() => {
                    stop_discovery.cancel();
                    discovery.await
                }
                result = &mut discovery => result,
            };
            failure = failure.or(result.err());
        }

        // Only this owning Turn can publish. A second read compares the bound
        // MCP fragment, so an unrelated preference save need not restart it.
        let current = source() == saved && eligible();
        let published = {
            let mut state = self
                .0
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let published = current && eligible();
            if published {
                if let Some(candidate) = &candidate {
                    let mut next = candidate
                        .0
                        .state
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    state.server_errors.append(&mut next.server_errors);
                    if let Some(error) = failure {
                        for endpoint in &candidate.0.endpoints {
                            state
                                .server_errors
                                .entry(endpoint.id.clone())
                                .or_insert(error);
                        }
                    } else {
                        // Leave failed workers with the candidate so retirement also
                        // observes process cleanup before a later turn reconnects.
                        let (open, closed): (BTreeMap<_, _>, _) =
                            std::mem::take(&mut next.connections)
                                .into_iter()
                                .partition(|(_, connection)| connection.connected());
                        next.connections = closed;
                        state.connections.extend(open);
                        state.tools.append(&mut next.tools);
                        state.resources.append(&mut next.resources);
                        state.handle = next.handle.take().or_else(|| state.handle.take());
                    }
                }
                if failure.is_none()
                    && !desired.is_empty()
                    && !state
                        .connections
                        .values()
                        .any(|connection| connection.is_open())
                {
                    failure = state
                        .result
                        .and_then(Result::err)
                        .or(Some(McpError::Unavailable));
                }
                if cleanup_unconfirmed
                    || !state.live.blocked_stdio.is_empty()
                        && desired.iter().any(|endpoint| {
                            endpoint
                                .stdio_identity()
                                .is_some_and(|target| state.live.blocked_stdio.contains(&target))
                        })
                {
                    failure = Some(McpError::CleanupUnconfirmed);
                }
                if let Ok(config) = &saved {
                    state.server_errors.retain(|id, error| {
                        *error != McpError::InvalidConfig || config.servers.contains_key(id)
                    });
                    for (id, row) in &config.servers {
                        if row.endpoint(id).is_err() {
                            state
                                .server_errors
                                .insert(id.clone(), McpError::InvalidConfig);
                        } else if state.server_errors.get(id) == Some(&McpError::InvalidConfig) {
                            state.server_errors.remove(id);
                        }
                    }
                }
                state.live.endpoints = desired;
                // A later legacy window may resume only the last adopted
                // configuration. It must never restore a withdrawn binding.
                state.live.pinned = Some(saved.clone().unwrap_or_default());
                state.live.revision = Some(saved);
                state.result = Some(failure.map_or(Ok(()), Err));
            }
            state
                .live
                .retire_candidate(broker.mode_snapshot().1 == version);
            published
        };
        if self.settle_retiring().await && published {
            self.0
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .result = Some(Err(McpError::CleanupUnconfirmed));
        }
    }

    async fn settle_retiring(&self) -> bool {
        let connections: Vec<_> = self
            .0
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .live
            .retiring
            .iter()
            .map(|(_, connection)| connection.clone())
            .collect();
        if connections.is_empty() {
            return false;
        }
        let deadline = tokio::time::Instant::now() + transport::CLOSE_TIMEOUT;
        let results = futures::future::join_all(connections.iter().map(|connection| async {
            tokio::time::timeout_at(deadline, connection.wait_closed())
                .await
                .unwrap_or(McpProbeCleanup::Unconfirmed)
        }))
        .await;
        let mut state = self
            .0
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut cleanup_unconfirmed = false;
        for (index, (target, _)) in std::mem::take(&mut state.live.retiring)
            .into_iter()
            .enumerate()
        {
            if let Some(target) = target
                && results[index] == McpProbeCleanup::Unconfirmed
            {
                cleanup_unconfirmed = true;
                state.live.blocked_stdio.insert(target);
                tracing::warn!(
                    event = "mcp_cleanup_unconfirmed",
                    code = McpError::CleanupUnconfirmed.code()
                );
            }
        }
        cleanup_unconfirmed
    }
}

// A closed connection requires a fresh discovery on the next regular turn.
fn keep_endpoint(state: &State, endpoint: &Endpoint) -> bool {
    state
        .connections
        .get(&endpoint.id)
        .is_some_and(|c| c.is_open())
}

fn retire_changed(state: &mut State, desired: &[Endpoint], allow_network: bool) {
    let removals: Vec<_> = state
        .live
        .endpoints
        .iter()
        .filter(|endpoint| {
            !desired.contains(endpoint)
                || !state
                    .connections
                    .get(&endpoint.id)
                    .is_some_and(|c| c.connected())
        })
        .map(|endpoint| (endpoint.id.clone(), endpoint.stdio_identity()))
        .collect();
    for (id, target) in removals {
        state.live.endpoints.retain(|endpoint| endpoint.id != id);
        state.server_errors.remove(&id);
        state.tools.retain(|_, tool| tool.server_id() != id);
        state.resources.remove(&id);
        if let Some(connection) = state.connections.remove(&id) {
            connection.close(true, allow_network);
            state.live.retiring.push((target, connection));
        }
    }
}

#[tokio::test(start_paused = true)]
async fn retirement_keeps_confirmed_siblings_when_one_wait_times_out() {
    let owner = McpSession::new(McpConfig::default()).unwrap();
    let connection = || {
        Arc::new(Connection::Http(transport::Connection::new(
            transport::build_client().unwrap(),
            "http://127.0.0.1/mcp".parse().unwrap(),
            Handle::current(),
            false,
        )))
    };
    let reclaimed = connection();
    reclaimed.close(false, false);
    let stalled = connection();
    owner
        .0
        .state
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .live
        .retiring = vec![
        (Some(PathBuf::from("confirmed-runner")), reclaimed),
        (None, stalled.clone()),
    ];
    assert!(!owner.settle_retiring().await);
    assert!(
        owner
            .0
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .live
            .blocked_stdio
            .is_empty()
    );
    stalled.close(false, false);
}
