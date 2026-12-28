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
    validate("quad.wgsl", include_str!("../shaders/quad.wgsl"));
    validate("text.wgsl", include_str!("../shaders/text.wgsl"));
    validate("panel.wgsl", include_str!("../shaders/panel.wgsl"));
    validate("orb.wgsl", include_str!("../shaders/orb.wgsl"));
    validate("gap_line.wgsl", include_str!("../shaders/gap_line.wgsl"));
    validate("grid.wgsl", include_str!("../shaders/grid.wgsl"));
    validate("shadow.wgsl", include_str!("../shaders/shadow.wgsl"));
    validate("solid.wgsl", include_str!("../shaders/solid.wgsl"));
    validate("particles.wgsl", include_str!("../shaders/particles.wgsl"));
    validate("tidewater.wgsl", include_str!("../shaders/tidewater.wgsl"));
}
