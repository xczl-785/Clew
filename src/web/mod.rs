//! Session-local public web documents and bounded reading operations.

mod cache;
mod parallel;
pub use parallel::{ParallelClient, SearchResult, SearchSource, WebError, WebRetrieval};

pub use cache::*;
