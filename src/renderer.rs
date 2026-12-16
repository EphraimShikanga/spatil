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
mod shader_tests {
    // GPU-free WGSL validation via naga, the same front-end wgpu uses at
    // pipeline creation, so a shader error fails tests instead of the compositor.
    fn validate(name: &str, src: &str) {
        let module = naga::front::wgsl::parse_str(src)
            .unwrap_or_else(|e| panic!("{name}: WGSL parse error:\n{}", e.emit_to_string(src)));
        naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::all(),
        )
        .validate(&module)
        .unwrap_or_else(|e| panic!("{name}: WGSL validation error: {e:?}"));
    }

    #[test]
    fn shaders_are_valid() {
        validate("quad.wgsl", include_str!("shaders/quad.wgsl"));
        validate("backdrop.wgsl", include_str!("shaders/backdrop.wgsl"));
        validate("grid.wgsl", include_str!("shaders/grid.wgsl"));
        validate("particles.wgsl", include_str!("shaders/particles.wgsl"));
        validate("shadow.wgsl", include_str!("shaders/shadow.wgsl"));
        validate("orb.wgsl", include_str!("shaders/orb.wgsl"));
        validate("text.wgsl", include_str!("shaders/text.wgsl"));
        validate("panel.wgsl", include_str!("shaders/panel.wgsl"));
        validate("night_light.wgsl", include_str!("shaders/night_light.wgsl"));
    }
}
