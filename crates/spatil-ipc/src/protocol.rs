use std::path::PathBuf;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SpatilEvent {
    pub event: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window_id: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<serde_json::Value>,
}

impl SpatilEvent {
    pub fn new(event: impl Into<String>, window_id: u32) -> Self {
        Self {
            event: event.into(),
            window_id: Some(window_id),
            data: None,
        }
    }

    pub fn with_data(event: impl Into<String>, data: serde_json::Value) -> Self {
        Self {
            event: event.into(),
            window_id: None,
            data: Some(data),
        }
    }
}

/// A command from a script. Deliberately loose (name + optional target + float
/// args) so one malformed field is logged and ignored, not fatal to the socket.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SpatilCommand {
    pub command: String,
    #[serde(default)]
    pub window_id: Option<u32>,
    #[serde(default)]
    pub args: Vec<f32>,
    #[serde(default)]
    pub text: Option<String>,
    #[serde(default)]
    pub lines: Vec<String>,
}

impl SpatilCommand {
    pub fn new(command: impl Into<String>) -> Self {
        Self {
            command: command.into(),
            ..Self::default()
        }
    }
}

/// `$XDG_RUNTIME_DIR/<name>.sock`, falling back to `/tmp` only if the per-user
/// runtime dir is unset.
pub fn socket_path(socket_name: &str) -> PathBuf {
    let file = format!("{socket_name}.sock");
    match std::env::var_os("XDG_RUNTIME_DIR") {
        Some(dir) if !dir.is_empty() => PathBuf::from(dir).join(file),
        _ => PathBuf::from("/tmp").join(file),
    }
}
