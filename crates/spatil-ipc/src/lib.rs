//! The IPC wire protocol, and a blocking client for it.

mod client;
mod protocol;

pub use client::Client;
pub use protocol::{SpatilCommand, SpatilEvent, socket_path};
