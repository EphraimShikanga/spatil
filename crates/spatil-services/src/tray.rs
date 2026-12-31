pub mod bus;
pub mod icon;
pub mod menu;

use std::sync::mpsc::{Sender, channel};

use menu::DbusMenuNode;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayRole {
    Unavailable,
    Owner,
    Guest,
}

impl Default for TrayRole {
    fn default() -> Self {
        Self::Unavailable
    }
}

impl TrayRole {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Unavailable => "unavailable",
            Self::Owner => "owner",
            Self::Guest => "guest",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayStatus {
    Passive,
    Active,
    NeedsAttention,
}

impl TrayStatus {
    pub fn parse(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "passive" => Self::Passive,
            "needsattention" => Self::NeedsAttention,
            _ => Self::Active,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Passive => "passive",
            Self::Active => "active",
            Self::NeedsAttention => "needs_attention",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct TrayPixmap {
    pub width: u32,
    pub height: u32,
    pub bgra: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TrayItem {
    pub key: String,
    pub bus: String,
    pub owner: Option<String>,
    pub path: String,
    pub id: String,
    pub title: String,
    pub status: TrayStatus,
    pub icon_name: String,
    pub pixmap: Option<TrayPixmap>,
    pub menu: Option<String>,
    pub tooltip: String,
}

impl TrayItem {
    pub fn visible(&self) -> bool {
        self.status != TrayStatus::Passive
    }

    pub fn answers_to(&self, name: &str) -> bool {
        self.bus == name || self.owner.as_deref() == Some(name)
    }

    pub fn pixels(&self) -> Option<&[u8]> {
        self.pixmap.as_ref().map(|p| p.bgra.as_slice())
    }
}

pub enum TrayEvent {
    Unavailable,
    Role(TrayRole),
    Discovered { bus: String, path: String },
    Changed(String),
    OwnerLost(String),
    Updated(Box<TrayItem>),
    Removed(String),
    Menu { key: String, root: Box<DbusMenuNode> },
}

pub enum TrayRequest {
    Refresh { bus: String, path: String },
    Activate { bus: String, path: String, x: i32, y: i32 },
    SecondaryActivate { bus: String, path: String, x: i32, y: i32 },
    ContextMenu { bus: String, path: String, x: i32, y: i32 },
    Scroll { bus: String, path: String, delta: i32 },
    FetchMenu { bus: String, path: String, key: String },
    MenuEvent { bus: String, path: String, id: i32 },
}

impl TrayRequest {
    pub fn address(&self) -> (&str, &str) {
        match self {
            Self::Refresh { bus, path }
            | Self::Activate { bus, path, .. }
            | Self::SecondaryActivate { bus, path, .. }
            | Self::ContextMenu { bus, path, .. }
            | Self::Scroll { bus, path, .. }
            | Self::FetchMenu { bus, path, .. }
            | Self::MenuEvent { bus, path, .. } => (bus, path),
        }
    }
}

pub fn spawn(events: calloop::channel::Sender<TrayEvent>) -> Option<Sender<TrayRequest>> {
    let (request_tx, request_rx) = channel::<TrayRequest>();
    let spawned = std::thread::Builder::new()
        .name("spatil-tray".into())
        .spawn(move || bus::run(events, request_rx));
    match spawned {
        Ok(_) => Some(request_tx),
        Err(err) => {
            tracing::warn!("could not start the tray thread: {err}; system tray disabled");
            None
        }
    }
}
