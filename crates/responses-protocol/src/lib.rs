//! Application-independent Responses protocol core.
//!
//! Explicit modes share raw stream state and complete-body validation.
//! Experimental Pi conversion APIs are not part of this library:
//! ```compile_fail
//! use responses_protocol::pi_compat::responses::ResponseSession;
//! ```
mod failure;
mod mode;
mod session;
mod wire_json;
pub use failure::ServiceFailure;
pub use mode::{Mode, validate_complete_response};
pub use session::{ContentPreview, ProcessPreview, Session};
pub use wire_json::parse_wire_json;

/// Safe protocol diagnostics, without provider message text.
#[derive(Debug)]
pub enum Error {
    Invalid(String),
    IncompleteToolIdentity(&'static str),
    MalformedToolArguments(&'static str),
    MissingTerminal,
    DuplicateToolCallId,
    Refusal,
    OutputLimitReached,
    ContextExhausted,
    IncompleteUnknown,
    InputOverflow,
    ServiceFailure(ServiceFailure),
}
