//! The IPC wire protocol, and a blocking client for it.

#[cfg(unix)]
mod client;
mod protocol;

#[cfg(unix)]
pub use client::Client;
pub use protocol::{SpatilCommand, SpatilEvent, socket_path};
