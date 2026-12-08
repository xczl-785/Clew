//! Local pipe client and typed frames for the opt-in Clew application transport.
mod client;
pub mod wire;
pub use client::{Client, ClientHandle};
