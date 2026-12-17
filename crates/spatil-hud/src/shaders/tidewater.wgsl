// Tidewater, one full-screen pass from the camera ray: the sky by the hour and the water under
// it. Colours shade in sRGB, as the Tidewater design does, and convert to linear at the end.

struct World {
    inv_view_proj: mat4x4<f32>,
    // xyz the eye, w the water's time in seconds.
    eye: vec4<f32>,
    // rgb, then 1 when the light is the moon.
    zenith: vec4<f32>,
    horizon: vec4<f32>,
    // rgb, then how tight the sun's disc is.
    light: vec4<f32>,
    // xyz the sun's direction, w its glow.
    sun: vec4<f32>,
    // night (stars), opacity, design units per world unit, the water's height in world units.
    params: vec4<f32>,
};

@group(0) @binding(0) var<uniform> world: World;

struct VertexOutput {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) ndc: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) i: u32) -> VertexOutput {
    let uv = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    var out: VertexOutput;
    let ndc = uv * 2.0 - 1.0;
    out.clip_position = vec4<f32>(ndc, 1.0, 1.0);
    out.ndc = ndc;
    return out;
}

fn hash3(p_in: vec3<f32>) -> f32 {
    var p = fract(p_in * 0.3183099 + 0.1);
    p = p * 17.0;
    return fract(p.x * p.y * p.z * (p.x + p.y + p.z));
}

fn to_linear(c: vec3<f32>) -> vec3<f32> {
    let lo = c / 12.92;
    let hi = pow((c + 0.055) / 1.055, vec3<f32>(2.4));
    return select(hi, lo, c <= vec3<f32>(0.04045));
}

fn sky(d: vec3<f32>) -> vec3<f32> {
    var c = mix(world.horizon.rgb, world.zenith.rgb, pow(max(d.y, 0.0), 0.55));
    if (d.y < 0.0) {
        c = world.horizon.rgb * 0.55;
    }
    let s = max(dot(d, world.sun.xyz), 0.0);
    let star = step(0.9992, hash3(floor(d * 520.0))) * world.params.x * smoothstep(0.02, 0.3, d.y);
    c += vec3<f32>(star * 0.9);
    c += world.light.rgb * (pow(s, world.light.w) * 0.28 + pow(s, 12.0) * world.sun.w);
    let light = disc_light(d);
    return mix(c, light.rgb, light.a * disc(d));
}

const DISC: f32 = 0.0165;

// How much of the sun's or moon's disc covers this direction, its edge a pixel soft.
fn disc(d: vec3<f32>) -> f32 {
    let off = length(d - world.sun.xyz);
    return 1.0 - smoothstep(DISC - 0.0007, DISC + 0.0007, off);
}

// The disc's colour, and how much of it is lit.
fn disc_light(d: vec3<f32>) -> vec4<f32> {
    if (world.zenith.w < 0.5) {
        return vec4<f32>(min(world.light.rgb * 1.15 + 0.08, vec3<f32>(1.0)), 1.0);
    }
    // The moon: a shadow across its upper left, and a few darker seas.
    let p = (d - world.sun.xyz).xy / DISC;
    let lit = smoothstep(0.82, 1.12, length(p - vec2<f32>(-0.62, 0.3)));
    var seas = smoothstep(0.34, 0.2, length(p - vec2<f32>(0.4, 0.28)));
    seas += smoothstep(0.26, 0.14, length(p - vec2<f32>(0.22, -0.34)));
    seas += smoothstep(0.2, 0.1, length(p - vec2<f32>(0.66, -0.12)));
    let face = vec3<f32>(0.9, 0.93, 0.97) * (1.0 - 0.16 * min(seas, 1.0));
    return vec4<f32>(face, lit);
}

fn swell(p: vec2<f32>, t: f32) -> vec2<f32> {
    var g = vec2<f32>(cos(p.x * 0.9 + t * 0.6) * 0.5, cos(p.y * 1.3 + t * 0.8) * 0.4);
    g += vec2<f32>(cos((p.x + p.y) * 2.1 + t * 1.3)) * 0.2;
    g += vec2<f32>(cos(p.x * 1.7 - p.y * 2.6 + t * 1.7)) * 0.12;
    g += vec2<f32>(cos(p.x * 5.3 + p.y * 3.1 + t * 2.9), cos(p.x * -2.7 + p.y * 6.1 + t * 3.3)) * 0.05;
    return g;
}

@fragment
fn fs_main(in: VertexOutput) -> @location(0) vec4<f32> {
    let near_h = world.inv_view_proj * vec4<f32>(in.ndc, 0.0, 1.0);
    let far_h = world.inv_view_proj * vec4<f32>(in.ndc, 1.0, 1.0);
    let d = normalize(far_h.xyz / far_h.w - near_h.xyz / near_h.w);
    let unit = world.params.z;
    // The water is the plane y = 0 here: the eye is measured from its surface.
    let eye = (world.eye.xyz - vec3<f32>(0.0, world.params.w, 0.0)) * unit;
    var c: vec3<f32>;
    if (d.y >= -0.0005 || eye.y <= 0.0) {
        c = sky(d);
    } else {
        let p = eye + d * (-eye.y / d.y);
        let g = swell(p.xz, world.eye.w) * 0.06;
        let n = normalize(vec3<f32>(-g.x, 1.0, -g.y));
        let v = normalize(eye - p);
        let fres = 0.04 + 0.96 * pow(1.0 - max(dot(n, v), 0.0), 5.0);
        let r = reflect(-v, n);
        let sky_c = mix(world.horizon.rgb, world.zenith.rgb, pow(max(r.y, 0.0), 0.55));
        let glint = pow(max(dot(r, world.sun.xyz), 0.0), 240.0) * 2.2;
        let deep = world.horizon.rgb * 0.07 + vec3<f32>(0.008, 0.012, 0.018);
        c = mix(deep, sky_c, fres) + world.light.rgb * glint;
        let fog = smoothstep(8.0, 70.0, length(p.xz - eye.xz));
        c = mix(c, world.horizon.rgb * 0.97, fog);
    }
    return vec4<f32>(to_linear(clamp(c, vec3<f32>(0.0), vec3<f32>(1.0))), world.params.y);
}
