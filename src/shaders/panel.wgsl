struct PanelUniform {
    screen: vec4<f32>,
    fill: vec4<f32>,
    notch: vec4<f32>,
    tint: vec4<f32>,
};

@group(0) @binding(0)
var<uniform> panel: PanelUniform;

const ALPHA_CUTOFF: f32 = 0.004;
const SHADOW_PX: f32 = 18.0;
const SHADOW_DROP_PX: f32 = 5.0;

const SURFACE: u32 = 0u;
const HIGHLIGHT: u32 = 1u;
const RULE: u32 = 2u;
const FILL: u32 = 3u;
const ARC: u32 = 5u;
const OUTLINE: u32 = 6u;
const DROP: u32 = 7u;
const RING_WIDTH_PX: f32 = 2.5;
const TAU: f32 = 6.28318530718;

struct VertexOutput {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) local: vec2<f32>,
    @location(1) half_size: vec2<f32>,
    @location(2) radius: f32,
    @location(3) alpha: f32,
    @location(4) @interpolate(flat) kind: u32,
    @location(5) fill: vec4<f32>,
    @location(6) level: f32,
};

fn quad_corner(vertex_index: u32) -> vec2<f32> {
    let tri = vertex_index / 3u;
    let k = vertex_index % 3u;
    var c = vec2<f32>(0.0, 0.0);
    if (tri == 0u) {
        if (k == 1u) { c = vec2<f32>(1.0, 0.0); }
        else if (k == 2u) { c = vec2<f32>(0.0, 1.0); }
    } else {
        if (k == 0u) { c = vec2<f32>(1.0, 0.0); }
        else if (k == 1u) { c = vec2<f32>(1.0, 1.0); }
        else { c = vec2<f32>(0.0, 1.0); }
    }
    return c;
}

@vertex
fn vs_main(
    @builtin(vertex_index) vertex_index: u32,
    @location(0) rect: vec4<f32>,
    @location(1) params: vec4<f32>,
    @location(2) fill: vec4<f32>,
) -> VertexOutput {
    let kind = u32(params.z + 0.5);
    // Surfaces grow their quad so the shadow has somewhere to fall.
    var pad = select(0.0, SHADOW_PX * panel.screen.z, kind == SURFACE);
    if (kind == DROP) {
        pad = params.w * panel.screen.z * 2.0;
    }
    let size = vec2<f32>(rect.z, rect.w);
    let corner = quad_corner(vertex_index);
    let pixel = vec2<f32>(rect.x, rect.y) - pad + corner * (size + 2.0 * pad);

    var out: VertexOutput;
    out.clip_position = vec4<f32>(
        pixel.x / max(panel.screen.x, 1.0) * 2.0 - 1.0,
        1.0 - pixel.y / max(panel.screen.y, 1.0) * 2.0,
        0.0,
        1.0,
    );
    out.half_size = size * 0.5;
    out.local = pixel - (vec2<f32>(rect.x, rect.y) + out.half_size);
    out.radius = params.x;
    out.alpha = params.y;
    out.kind = kind;
    out.fill = fill;
    out.level = params.w;
    return out;
}

// Signed distance to a rounded box, in pixels: negative inside, zero on the edge.
fn rounded_box(p: vec2<f32>, half_size: vec2<f32>, radius: f32) -> f32 {
    let r = min(radius, min(half_size.x, half_size.y));
    let q = abs(p) - half_size + vec2<f32>(r, r);
    return length(max(q, vec2<f32>(0.0, 0.0))) + min(max(q.x, q.y), 0.0) - r;
}

fn over(dst: vec4<f32>, src: vec4<f32>) -> vec4<f32> {
    let a = src.a + dst.a * (1.0 - src.a);
    if (a <= 0.0001) {
        return vec4<f32>(0.0, 0.0, 0.0, 0.0);
    }
    let rgb = (src.rgb * src.a + dst.rgb * dst.a * (1.0 - src.a)) / a;
    return vec4<f32>(rgb, a);
}

@fragment
fn fs_main(in: VertexOutput) -> @location(0) vec4<f32> {
    let d = rounded_box(in.local, in.half_size, in.radius);
    let aa = max(fwidth(d), 0.5);
    let inside = 1.0 - smoothstep(-aa, aa, d);

    var color = vec4<f32>(0.0);

    if (in.kind == SURFACE) {
        let k = panel.screen.z;
        let shadow_d = rounded_box(in.local - vec2<f32>(0.0, SHADOW_DROP_PX * k), in.half_size, in.radius);
        let s = 1.0 - smoothstep(-6.0 * k, SHADOW_PX * k, shadow_d);
        color = vec4<f32>(0.0, 0.0, 0.0, s * s * 0.4);

        // Same enamel as the orb: lit from above, a little darker toward the bottom.
        let v = clamp(in.local.y / max(in.half_size.y, 1.0), -1.0, 1.0);
        let body = panel.fill.rgb * mix(1.18, 0.9, v * 0.5 + 0.5);
        color = over(color, vec4<f32>(body, panel.fill.a * inside));

        let rim = inside * smoothstep(-2.0 * aa, 0.0, d);
        let top = smoothstep(0.1, -0.9, v);
        let rim_rgb = mix(vec3<f32>(0.0), vec3<f32>(1.0), top);
        color = over(color, vec4<f32>(rim_rgb, rim * mix(0.4, 0.16, top)));
    } else if (in.kind == HIGHLIGHT) {
        color = vec4<f32>(panel.tint.rgb, panel.tint.a * inside);
        let notch_c = in.local - vec2<f32>(-in.half_size.x + 5.0, 0.0);
        let notch_d = rounded_box(notch_c, vec2<f32>(1.5, in.half_size.y * 0.42), 1.5);
        let notch = 1.0 - smoothstep(-aa, aa, notch_d);
        color = over(color, vec4<f32>(panel.notch.rgb, panel.notch.a * notch));
    } else if (in.kind == RULE) {
        color = vec4<f32>(1.0, 1.0, 1.0, 0.09 * inside);
    } else if (in.kind == FILL) {
        color = vec4<f32>(in.fill.rgb, in.fill.a * inside);
    } else if (in.kind == ARC) {
        // SVG `<circle r=R stroke-width=2.5>` dashed from twelve clockwise, butt caps.
        let r = length(in.local);
        let half_w = RING_WIDTH_PX * panel.screen.z * 0.5;
        let band = 1.0 - smoothstep(-0.5, 0.5, abs(r - in.radius) - half_w);
        let turn = fract(atan2(in.local.x, -in.local.y) / TAU + 1.0);
        var edge = -1.0;
        if (in.level < 1.0) {
            let inside_turn = min(turn, in.level - turn);
            let outside_turn = min(turn - in.level, 1.0 - turn);
            edge = select(outside_turn, -inside_turn, turn <= in.level) * TAU * r;
        }
        let lit = 1.0 - smoothstep(-0.5, 0.5, edge);
        color = vec4<f32>(in.fill.rgb, in.fill.a * band * lit);
    } else if (in.kind == OUTLINE) {
        // `box-shadow: 0 0 0 w inset`: a band just inside the edge.
        let w = in.level * panel.screen.z;
        let inner = 1.0 - smoothstep(-aa, aa, d + w);
        color = vec4<f32>(in.fill.rgb, in.fill.a * (inside - inner));
    } else if (in.kind == DROP) {
        // `box-shadow` blur b: a Gaussian of sigma b/2 about the shape's edge.
        let sigma = max(in.level * panel.screen.z * 0.5, 0.5);
        let s = 1.0 - smoothstep(-2.0 * sigma, 2.0 * sigma, d);
        color = vec4<f32>(in.fill.rgb, in.fill.a * s);
    } else {
        let r = length(in.local);
        let outer = min(in.half_size.x, in.half_size.y);
        let ring_w = RING_WIDTH_PX * panel.screen.z;
        let band_sd = abs(r - (outer - ring_w * 0.5)) - ring_w * 0.5;
        let band = 1.0 - smoothstep(-0.6, 0.6, band_sd);
        // Screen y grows down, so clockwise-from-twelve is atan2(x, -y).
        let turn = fract(atan2(in.local.x, -in.local.y) / TAU + 1.0);
        let edge = 0.8 / max(TAU * r, 1.0);
        let lit = 1.0 - smoothstep(in.level - edge, in.level + edge, turn);
        let alpha = mix(0.18, 1.0, lit) * in.fill.a;
        color = vec4<f32>(in.fill.rgb, alpha * band);
    }

    let a = color.a * in.alpha;
    if (a < ALPHA_CUTOFF) {
        discard;
    }
    return vec4<f32>(color.rgb, a);
}
