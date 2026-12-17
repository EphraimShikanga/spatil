//! Spatil's renderer in the browser: a Strata scene, the orb and card from a HUD frame, and the console.

pub mod console;
pub mod render;
pub mod scene;
#[cfg(target_arch = "wasm32")]
mod web;
