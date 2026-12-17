pub mod backdrop;
mod camera;
pub mod cursor;
pub mod dmabuf;
mod frame;
pub mod grid;
mod lock;
pub mod night_light;
pub mod orb;
pub mod particles;
pub mod pipeline;
pub mod scene_params;
pub mod shadow;
mod state;
mod textures;

pub use dmabuf::{query_dmabuf_modifiers, query_render_modifiers};
pub(crate) use dmabuf::query_render_node_dev_t;
pub use frame::FrameDraw;
pub use lock::LockView;
pub(crate) use state::device_features;
pub use state::{HudQuad, WgpuState};
pub use textures::SurfaceQuad;

#[cfg(test)]
#[path = "tests/renderer.rs"]
mod shader_tests;
