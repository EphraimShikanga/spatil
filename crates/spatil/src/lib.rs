//! Spatil: a 3D spatial Wayland compositor (the `spatil` binary) and its HUD toolkit, shared
//! with the `spatil-settings` client.

pub mod backend;
pub mod capture;
pub mod config_watcher;
pub mod cursor;
pub mod familiar;
#[cfg(feature = "design-fixture")]
pub mod fixture;
pub mod frame_stats;
pub mod handlers;
pub mod hud;
pub mod input;
pub mod ipc;
pub mod log_ring;
pub mod output;
pub mod renderer;
pub mod scene;
pub mod services;
pub mod settings;
pub mod state;
