//! Compile-time backend metadata. Runtime policy support requires separate checks.

/// Source revision used for the backend crates in Cargo.toml and Cargo.lock.
pub const MXC_REVISION: &str = "6cd3d58f05d3447e67109cfb75e042803b843ca4";

/// Whether this build includes the Windows backend.
///
/// This is not a PSEC availability or policy enforcement probe.
pub const fn is_compiled_for_windows() -> bool {
    cfg!(all(windows, feature = "helper-backend"))
}

// Reference each selected backend API at compile time without calling it.
#[cfg(all(windows, feature = "helper-backend"))]
const _: () = {
    let _ = std::mem::size_of::<appcontainer_common::base_container_runner::BaseContainerRunner>();
    let _ = std::mem::size_of::<learning_mode_windows::SecurityEnvironmentApi>();
    let _ = std::mem::size_of::<wxc_common::models::ExecutionRequest>();
};

// Derived from OpenAI Codex, Apache-2.0:
// codex-rs/mxc-sandbox/src/native.rs at 59cd242d5ea7464c8450b9f50a802ffdba0a7407.
// Modification: retained only the ETW import linkage for the independent crate.
// Required by the upstream tracelogging 1.2.3 pin on both Windows toolchains.
#[cfg(all(windows, feature = "helper-backend"))]
#[link(name = "advapi32")]
unsafe extern "system" {}
