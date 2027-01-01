struct Magnifier {
    // From the screen's uv to the upright one: u.x = m.x * s.x + m.y * s.y + o.x, u.y = m.z * s.x + m.w * s.y + o.y
    m: vec4<f32>,
    o: vec4<f32>,
    // The part of the frame that fills the screen: its corner and its size, both in uv.
    part: vec4<f32>,
    // Where the words are on the upright screen, in uv; no size: there are none.
    words: vec4<f32>,
    // The night light, which the frame already has.
    light: vec4<f32>,
};
@group(0) @binding(0) var frame: texture_2d<f32>;
@group(0) @binding(1) var label: texture_2d<f32>;
@group(0) @binding(2) var smooth_sampler: sampler;
@group(0) @binding(3) var<uniform> magnifier: Magnifier;

struct VsOut {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) vertex_index: u32) -> VsOut {
    let x = f32(i32(vertex_index) / 2) * 4.0 - 1.0;
    let y = f32(i32(vertex_index) & 1) * 4.0 - 1.0;
    var out: VsOut;
    out.position = vec4<f32>(x, y, 0.0, 1.0);
    out.uv = vec2<f32>(x * 0.5 + 0.5, 0.5 - y * 0.5);
    return out;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let m = magnifier.m;
    let upright = vec2<f32>(m.x * in.uv.x + m.y * in.uv.y, m.z * in.uv.x + m.w * in.uv.y) + magnifier.o.xy;
    let color = textureSampleLevel(frame, smooth_sampler, magnifier.part.xy + upright * magnifier.part.zw, 0.0);
    if magnifier.words.z <= 0.0 {
        return vec4<f32>(color.rgb, 1.0);
    }
    let at = (upright - magnifier.words.xy) / magnifier.words.zw;
    let word = textureSampleLevel(label, smooth_sampler, at, 0.0);
    let inside = select(0.0, 1.0, all(at >= vec2<f32>(0.0)) && all(at <= vec2<f32>(1.0)));
    let over = word * inside;
    return vec4<f32>(color.rgb * (1.0 - over.a) + over.rgb * magnifier.light.rgb, 1.0);
}
