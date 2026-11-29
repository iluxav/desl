//! The desl daemon (SPEC.md "Architecture"): owns the store, every agent process and all
//! thread state, and serves clients over one Unix socket.

pub mod document;
pub mod engine;
pub mod files;
pub mod git;
pub mod handover;
pub mod notify;
pub mod picture;
pub mod projector;
pub mod pty;
pub mod server;
pub mod store;
pub mod unit;
