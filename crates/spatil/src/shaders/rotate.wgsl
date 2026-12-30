struct Rotate {
    // src.x = m.x * u + m.y * v + o.x; src.y = m.z * u + m.w * v + o.y
    m: vec4<f32>,
    // o.z: nothing in the picture is see-through.
    o: vec4<f32>,
};
@group(0) @binding(0) var frame: texture_2d<f32>;
@group(0) @binding(1) var frame_sampler: sampler;
@group(0) @binding(2) var<uniform> rotate: Rotate;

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
    let src = vec2<f32>(
        rotate.m.x * in.uv.x + rotate.m.y * in.uv.y + rotate.o.x,
        rotate.m.z * in.uv.x + rotate.m.w * in.uv.y + rotate.o.y,
    );
    let color = textureSample(frame, frame_sampler, src);
    return vec4<f32>(color.rgb, max(color.a, rotate.o.z));
}
