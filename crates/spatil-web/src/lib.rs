//! Spatil's renderer in the browser: the landing's world, its camera and physics, and the console.

pub mod console;
pub mod render;
pub mod scene;
#[cfg(target_arch = "wasm32")]
mod web;
