//! Spatil in the browser: the landing's world, its camera and physics, the console, and Familiar.

pub mod console;
pub mod desk;
pub mod render;
pub mod scene;
pub mod screens;
#[cfg(target_arch = "wasm32")]
mod web;
