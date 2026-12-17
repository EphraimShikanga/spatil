//! The HUD toolkit, and the renderer that draws it over any wgpu target.

pub mod canvas;
pub mod css3d;
pub mod hudlog;
pub mod icons;
pub mod menu;
pub mod motion;
pub mod render;
pub mod text;
pub mod widgets;

#[cfg(test)]
#[path = "tests/lib.rs"]
mod shader_tests;
