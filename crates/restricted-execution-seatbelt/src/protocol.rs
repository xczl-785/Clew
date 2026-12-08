//! Backend facts independent of business stderr or exit-code interpretations.
//! Enum surface matches CodebaseAgent's independently authored Windows adapter;
//! no helper transport is needed for the directly spawned macOS launcher.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rejection {
    InvalidRequest,
    BackendUnavailable,
    UnsupportedPolicy,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExecutionFact {
    Unknown { started_observed: bool },
    NotStarted(Rejection),
    RootExited(i32),
    LaunchFailedUnconfirmed,
}
