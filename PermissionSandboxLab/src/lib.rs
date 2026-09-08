//! Simulated command execution; optional host I/O only for the explicit lab rule store.
pub mod model;
mod recovery;
pub mod rule_store;
pub mod runtime;
pub mod scenarios;

pub use model::*;
pub use runtime::ScenarioRunner;
