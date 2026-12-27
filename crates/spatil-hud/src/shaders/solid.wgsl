struct SolidUniform {
    view_proj: mat4x4<f32>,
    eye: vec4<f32>,
    // rgb, and how fast it hides things with distance.
    fog: vec4<f32>,
};

@group(0) @binding(0)
var<uniform> solid: SolidUniform;

struct Instance {
    @location(0) centre: vec3<f32>,
    @location(1) x: vec3<f32>,
    @location(2) y: vec3<f32>,
    @location(3) z: vec3<f32>,
    @location(4) color: vec4<f32>,
    // How much of it the fog never hides, and 1 for a ball.
    @location(5) look: vec2<f32>,
};

struct VertexOutput {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) world: vec3<f32>,
    @location(1) color: vec4<f32>,
    @location(2) @interpolate(flat) look: vec2<f32>,
    // The ball inside the box.
    @location(3) @interpolate(flat) ball: vec4<f32>,
};

// A corner of the box in [-1, 1], from its face (0 to 5) and the corner of that face (0 to 5).
fn corner(index: u32) -> vec3<f32> {
    var square = array<vec2<f32>, 6>(
        vec2<f32>(-1.0, -1.0), vec2<f32>(1.0, -1.0), vec2<f32>(1.0, 1.0),
        vec2<f32>(-1.0, -1.0), vec2<f32>(1.0, 1.0), vec2<f32>(-1.0, 1.0),
    );
    let face = index / 6u;
    let side = select(-1.0, 1.0, face % 2u == 1u);
    let p = square[index % 6u];
    switch face / 2u {
        case 0u: { return vec3<f32>(side, p.x, p.y); }
        case 1u: { return vec3<f32>(p.x, side, p.y); }
        default: { return vec3<f32>(p.x, p.y, side); }
    }
}

@vertex
fn vs_main(@builtin(vertex_index) index: u32, box: Instance) -> VertexOutput {
    let at = corner(index);
    var out: VertexOutput;
    out.world = box.centre + box.x * at.x + box.y * at.y + box.z * at.z;
    out.clip_position = solid.view_proj * vec4<f32>(out.world, 1.0);
    out.color = box.color;
    out.look = box.look;
    out.ball = vec4<f32>(box.centre, length(box.x));
    return out;
}

@fragment
fn fs_main(in: VertexOutput) -> @location(0) vec4<f32> {
    let ray = normalize(in.world - solid.eye.xyz);
    if (in.look.y > 0.5 && length(cross(in.ball.xyz - solid.eye.xyz, ray)) > in.ball.w) {
        discard;
    }
    let seen = max(exp(-solid.fog.w * distance(in.world, solid.eye.xyz)), in.look.x);
    return vec4<f32>(mix(solid.fog.rgb, in.color.rgb, seen), in.color.a);
}
