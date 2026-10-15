//! Application-independent native Responses protocol core.
//!
//! The public API consists of the raw session and its safe error type.
//! Experimental Pi conversion APIs are not part of this library:
//! ```compile_fail
//! use siwc_protocol::pi_compat::responses::ResponseSession;
//! ```
mod native;
pub use native::{Error, Session};
