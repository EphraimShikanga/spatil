//! Workers and models for the system services the shell shows: no Wayland, no GPU, no HUD.

pub mod apps;
pub mod backlight;
pub mod ddc;
pub mod bluez;
pub mod calendar_model;
pub mod idle;
pub mod logind;
pub mod mpris;
pub mod network;
pub mod nm;
pub mod notifications;
pub mod notify_model;
pub mod pipewire;
pub mod polkit;
pub mod power;
pub mod power_profiles;
pub mod running;
pub mod sanitize;
pub mod secret;
pub mod tray;
