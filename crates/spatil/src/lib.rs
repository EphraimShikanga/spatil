//! Spatil: a 3D spatial Wayland compositor.

pub mod backend;
pub mod capture;
pub mod children;
pub mod config_watcher;
pub mod cursor;
#[cfg(feature = "design-fixture")]
pub mod fixture;
pub mod frame_stats;
pub mod handlers;
pub mod input;
pub mod ipc;
pub mod log_ring;
pub mod output;
pub mod output_config;
pub mod outputs;
pub mod pick_share;
pub mod portal;
pub mod redraw;
pub mod renderer;
pub mod scanout;
pub mod scene;
pub mod shell;
pub mod state;
pub mod systemd;
pub mod x11;
