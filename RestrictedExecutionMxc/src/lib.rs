//! Independent Windows native MXC adapter.
//!
//! Explicit policies, trusted helper execution, and separately observed process
//! facts and resource reclamation. See README for the supported policy subset.

pub mod backend;
#[cfg(windows)]
pub mod execution;
pub mod protocol;
pub mod request;

#[cfg(windows)]
mod job;
#[cfg(windows)]
mod launcher;
