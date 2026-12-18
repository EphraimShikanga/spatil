//! The IPC wire protocol, and a blocking client for it.

pub mod catalogue;
#[cfg(unix)]
mod client;
pub mod msg;
mod protocol;

#[cfg(unix)]
pub use client::Client;
pub use protocol::{SpatilCommand, SpatilEvent, socket_path};
