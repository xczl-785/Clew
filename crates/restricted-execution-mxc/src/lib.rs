//! Independent Windows native MXC adapter.
//!
//! Explicit policies, trusted helper execution, and separately observed process
//! facts and resource reclamation. See README for the supported policy subset.

pub mod backend;
#[cfg(any(all(windows, feature = "helper-backend"), test))]
mod environment_filter;
pub mod diagnostics;
#[cfg(windows)]
pub mod execution;
pub mod protocol;
pub mod request;

#[cfg(windows)]
mod job;
#[cfg(windows)]
mod launcher;

#[cfg(windows)]
mod proc_thread_attr;

#[cfg(windows)]
mod stdio;

#[cfg(all(windows, test))]
mod proc_thread_attr_tests;

#[cfg(all(windows, feature = "helper-backend"))]
pub mod helper_backend;

#[cfg(all(windows, feature = "helper-backend"))]
mod volume_snapshot;
