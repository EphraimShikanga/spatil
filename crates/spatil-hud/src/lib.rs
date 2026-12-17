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
        validate("text.wgsl", include_str!("shaders/text.wgsl"));
        validate("panel.wgsl", include_str!("shaders/panel.wgsl"));
    }
}
