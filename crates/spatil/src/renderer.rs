pub mod backdrop;
pub use spatil_hud::world::{grid, pipeline, shadow, solid};
pub mod camera;
pub mod cursor;
pub mod dmabuf;
mod frame;
mod frozen;
mod lock;
pub mod magnifier;
pub mod night_light;
pub mod picture;
pub mod rotate;
pub(crate) mod scenery;
pub use spatil_hud::world::particles;
pub mod scene_params;
mod state;
pub(crate) mod textures;
mod waiting;

pub use dmabuf::{query_dmabuf_modifiers, query_render_modifiers};
pub(crate) use dmabuf::query_render_node_dev_t;
pub(crate) use frame::LABEL_ROOM;
pub use frame::{FrameDraw, RenderTarget};
pub use frozen::FrozenLine;
pub use lock::LockView;
pub use scenery::Scenery;
pub(crate) use state::device_features;
pub use state::{HudQuad, NestedSwapchain, WgpuState};
pub use textures::SurfaceQuad;
pub(crate) use waiting::{Label, RaisedPanel};
pub use waiting::{FlyingIcon, WaitingPanel};

#[cfg(test)]
#[path = "tests/renderer.rs"]
mod shader_tests;
