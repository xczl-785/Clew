//! Configurable simulated execution; host I/O is limited to configuration and explicit rule storage.
pub mod config;
pub mod model;
mod recovery;
pub mod rule_store;
pub mod runtime;

pub use model::*;
pub use runtime::ScenarioRunner;
