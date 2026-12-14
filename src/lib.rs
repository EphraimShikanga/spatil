//! Spatil: a 3D spatial Wayland compositor (the `spatil` binary) and its HUD toolkit, shared
//! with the `spatil-settings` client.

pub mod backend;
pub mod config;
pub mod cursor;
pub mod frame_stats;
pub mod handlers;
pub mod input;
pub mod ipc;
pub mod output;
pub mod renderer;
pub mod scene;
pub mod settings;
pub mod shell;
pub mod state;
pub mod text;
