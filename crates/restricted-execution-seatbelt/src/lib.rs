//! Independent fixed-source Codex Seatbelt policy and macOS execution adapter.
#[cfg(target_os = "macos")]
pub mod execution;
pub mod policy;
pub mod protocol;
pub mod request;
