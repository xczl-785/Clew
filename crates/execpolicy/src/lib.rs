//! Apache-2.0 Codex execpolicy core. See SOURCES.md for the pinned source and adaptations.
mod decision;
mod error;
pub mod executable_name;
mod parser;
mod policy;
pub mod rule;
pub use decision::Decision;
pub use error::{Error, Result};
pub use parser::PolicyParser;
pub use policy::{Evaluation, MatchOptions, Policy, RequirementsExecPolicy};
pub use rule::{PatternToken, PrefixPattern, PrefixRule, Rule, RuleMatch, RuleRef};
