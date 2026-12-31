//! Familiar's host side: the services behind it, and what it asks of the system.

pub use spatil_familiar::{agent, banner, card, control, level, panels, sample};

pub mod apps;
pub mod audio;
pub mod backlight;
pub mod bluetooth;
pub mod calendar;
pub mod ddc;
pub mod displays;
pub mod host;
pub mod idle;
pub mod launch;
pub mod module;
pub mod mpris;
pub mod network;
pub mod night_light;
pub mod nm;
pub mod notify;
pub mod output_power;
pub mod sleep;
pub mod power;
pub mod privacy;
pub mod services;
pub mod session;
pub mod tray;
