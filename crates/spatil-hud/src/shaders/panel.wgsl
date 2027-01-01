// The branches around derivatives are on flat inputs, the same over a whole primitive.
diagnostic(off, derivative_uniformity);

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
const GRADIENT: u32 = 8u;
const GRID: u32 = 9u;
const DOTS: u32 = 10u;
const RING: u32 = 11u;
const BORDER: u32 = 12u;
const STROKE: u32 = 13u;
const TRIANGLE: u32 = 14u;
const DOT: u32 = 15u;
const RING_WIDTH_PX: f32 = 2.5;
const TAU: f32 = 6.28318530718;
const PI: f32 = 3.14159265359;

struct VertexOutput {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) local: vec2<f32>,
    @location(1) half_size: vec2<f32>,
    @location(2) radius: f32,
    @location(3) alpha: f32,
    @location(4) @interpolate(flat) kind: u32,
    @location(5) fill: vec4<f32>,
    @location(6) level: f32,
    @location(7) fill2: vec4<f32>,
    @location(8) extra: vec4<f32>,
    @location(9) extra2: vec4<f32>,
    @location(10) clip: vec4<f32>,
    @location(11) clip_radius: f32,
    @location(12) backdrop: vec4<f32>,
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
    @location(3) fill2: vec4<f32>,
    @location(4) extra: vec4<f32>,
    @location(5) extra2: vec4<f32>,
    @location(6) clip: vec4<f32>,
    @location(7) clip_radius: vec4<f32>,
    @location(8) backdrop: vec4<f32>,
    @location(9) h0: vec4<f32>,
    @location(10) h1: vec4<f32>,
    @location(11) h2: vec4<f32>,
) -> VertexOutput {
    let kind = u32(params.z + 0.5);
    // Kinds that draw outside their rect grow the quad so they have somewhere to fall.
    var pad = 0.0;
    if (kind == SURFACE) {
        pad = SHADOW_PX * panel.screen.z;
    } else if (kind == DROP) {
        pad = params.w * panel.screen.z * 2.0;
    } else if (kind == RING) {
        pad = params.w * panel.screen.z + 1.0;
    } else if (kind == STROKE) {
        pad = extra.x;
    } else if (kind == DOT) {
        pad = params.w * panel.screen.z + 1.0;
    }
    let size = vec2<f32>(rect.z, rect.w);
    let corner = quad_corner(vertex_index);
    let local_px = vec2<f32>(rect.x, rect.y) - pad + corner * (size + 2.0 * pad);
    // A flat plate has the identity here; a CSS 3D one carries its plane's homography,
    // and emitting w lets the rasteriser interpolate `local` perspective-correctly.
    let s = vec3<f32>(dot(h0.xyz, vec3<f32>(local_px, 1.0)), dot(h1.xyz, vec3<f32>(local_px, 1.0)), dot(h2.xyz, vec3<f32>(local_px, 1.0)));

    var out: VertexOutput;
    out.clip_position = vec4<f32>(
        2.0 * s.x / max(panel.screen.x, 1.0) - s.z,
        s.z - 2.0 * s.y / max(panel.screen.y, 1.0),
        0.0,
        s.z,
    );
    out.half_size = size * 0.5;
    out.local = local_px - (vec2<f32>(rect.x, rect.y) + out.half_size);
    out.radius = params.x;
    out.alpha = params.y;
    out.kind = kind;
    out.fill = fill;
    out.level = params.w;
    out.fill2 = fill2;
    out.extra = extra;
    out.extra2 = extra2;
    out.clip = clip;
    out.clip_radius = clip_radius.x;
    out.backdrop = backdrop;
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

fn to_srgb(c: vec3<f32>) -> vec3<f32> {
    let lo = c * 12.92;
    let hi = 1.055 * pow(max(c, vec3<f32>(0.0)), vec3<f32>(1.0 / 2.4)) - 0.055;
    return select(hi, lo, c <= vec3<f32>(0.0031308));
}

fn to_linear(c: vec3<f32>) -> vec3<f32> {
    let lo = c / 12.92;
    let hi = pow(max((c + 0.055) / 1.055, vec3<f32>(0.0)), vec3<f32>(2.4));
    return select(hi, lo, c <= vec3<f32>(0.04045));
}

// A browser's sRGB `mix` of two linear colours, back to linear.
fn mix_srgb(a: vec3<f32>, b: vec3<f32>, t: f32) -> vec3<f32> {
    return to_linear(mix(to_srgb(a), to_srgb(b), t));
}

// Signed distance to a triangle (Inigo Quilez), negative inside.
fn triangle_sd(p: vec2<f32>, p0: vec2<f32>, p1: vec2<f32>, p2: vec2<f32>) -> f32 {
    let e0 = p1 - p0;
    let e1 = p2 - p1;
    let e2 = p0 - p2;
    let v0 = p - p0;
    let v1 = p - p1;
    let v2 = p - p2;
    let pq0 = v0 - e0 * clamp(dot(v0, e0) / dot(e0, e0), 0.0, 1.0);
    let pq1 = v1 - e1 * clamp(dot(v1, e1) / dot(e1, e1), 0.0, 1.0);
    let pq2 = v2 - e2 * clamp(dot(v2, e2) / dot(e2, e2), 0.0, 1.0);
    let s = sign(e0.x * e2.y - e0.y * e2.x);
    let d = min(min(vec2<f32>(dot(pq0, pq0), s * (v0.x * e0.y - v0.y * e0.x)),
                    vec2<f32>(dot(pq1, pq1), s * (v1.x * e1.y - v1.y * e1.x))),
                    vec2<f32>(dot(pq2, pq2), s * (v2.x * e2.y - v2.y * e2.x)));
    return -sqrt(d.x) * sign(d.y);
}

// Evan Wallace's closed form for a Gaussian-blurred rounded box.
fn erf2(x: vec2<f32>) -> vec2<f32> {
    let s = sign(x);
    let a = abs(x);
    var r = 1.0 + (0.278393 + (0.230389 + 0.078108 * (a * a)) * a) * a;
    r = r * r;
    return s - s / (r * r);
}

fn gaussian(x: f32, sigma: f32) -> f32 {
    return exp(-(x * x) / (2.0 * sigma * sigma)) / (sqrt(TAU) * sigma);
}

fn shadow_x(x: f32, y: f32, sigma: f32, corner: f32, half_size: vec2<f32>) -> f32 {
    let delta = min(half_size.y - corner - abs(y), 0.0);
    let curved = half_size.x - corner + sqrt(max(0.0, corner * corner - delta * delta));
    let integral = 0.5 + 0.5 * erf2((vec2<f32>(x, x) + vec2<f32>(-curved, curved)) * (sqrt(0.5) / sigma));
    return integral.y - integral.x;
}

fn box_shadow(p: vec2<f32>, half_size: vec2<f32>, sigma: f32, corner: f32) -> f32 {
    let low = p.y - half_size.y;
    let high = p.y + half_size.y;
    let start = clamp(-3.0 * sigma, low, high);
    let end = clamp(3.0 * sigma, low, high);
    let step = (end - start) / 4.0;
    var y = start + step * 0.5;
    var value = 0.0;
    for (var i = 0; i < 4; i = i + 1) {
        value = value + shadow_x(p.x, p.y - y, sigma, corner, half_size) * gaussian(y, sigma) * step;
        y = y + step;
    }
    return value;
}

// The covered fraction of a pixel footprint `fw` wide, centred on `u`, by lines [k·period, k·period + w).
fn line_coverage(u: f32, fw: f32, period: f32, w: f32) -> f32 {
    let f = max(fw, 0.0001);
    let m = u - floor(u / period) * period;
    let a = m - f * 0.5;
    let b = m + f * 0.5;
    var c = 0.0;
    for (var k = -1; k <= 1; k = k + 1) {
        let s = f32(k) * period;
        c = c + max(0.0, min(b, s + w) - max(a, s));
    }
    return clamp(c / f, 0.0, 1.0);
}

@fragment
fn fs_main(in: VertexOutput) -> @location(0) vec4<f32> {
    let k = panel.screen.z;
    let d = rounded_box(in.local, in.half_size, in.radius);
    let aa = max(fwidth(d), 0.5);
    let inside = 1.0 - smoothstep(-aa, aa, d);

    var color = vec4<f32>(0.0);

    if (in.kind == SURFACE) {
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
        color = vec4<f32>(1.0, 1.0, 1.0, panel.screen.w * inside);
    } else if (in.kind == FILL) {
        color = vec4<f32>(in.fill.rgb, in.fill.a * inside);
    } else if (in.kind == ARC) {
        // SVG `<circle r=R stroke-width=2.5>` dashed from twelve clockwise, butt caps.
        let r = length(in.local);
        let half_w = RING_WIDTH_PX * k * 0.5;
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
        // `box-shadow: inset dx dy 0 w`: inside the edge, outside the shape shrunk by w and moved.
        let w = in.level * k;
        let shifted = rounded_box(in.local - in.extra.xy, in.half_size - vec2<f32>(w), max(in.radius - w, 0.0));
        let inner = 1.0 - smoothstep(-aa, aa, shifted);
        color = vec4<f32>(in.fill.rgb, in.fill.a * inside * (1.0 - inner));
    } else if (in.kind == DROP) {
        let sigma = max(in.level * k * 0.5, 0.5);
        let s = box_shadow(in.local, in.half_size, sigma, min(in.radius, min(in.half_size.x, in.half_size.y)));
        color = vec4<f32>(in.fill.rgb, in.fill.a * s);
    } else if (in.kind == GRADIENT) {
        // CSS: 0deg points up, 90deg right; the line spans the box's projection on it.
        let a = in.extra.x * PI / 180.0;
        let dir = vec2<f32>(sin(a), -cos(a));
        let len = abs(2.0 * in.half_size.x * sin(a)) + abs(2.0 * in.half_size.y * cos(a));
        let t = dot(in.local, dir) / max(len, 0.0001) + 0.5;
        var f = 0.0;
        if (in.extra.z > in.extra.y) {
            f = clamp((t - in.extra.y) / (in.extra.z - in.extra.y), 0.0, 1.0);
        } else {
            f = select(0.0, 1.0, t >= in.extra.y);
        }
        // Premultiplied interpolation in sRGB, as browsers mix gradient stops.
        let pa = to_srgb(in.fill.rgb) * in.fill.a;
        let pb = to_srgb(in.fill2.rgb) * in.fill2.a;
        let alpha = mix(in.fill.a, in.fill2.a, f);
        let rgb = select(vec3<f32>(0.0), to_linear(mix(pa, pb, f) / alpha), alpha > 0.0001);
        color = vec4<f32>(rgb, alpha * inside);
    } else if (in.kind == GRID) {
        // `repeating-linear-gradient(0deg, c 0 w, transparent w P)` counts from the bottom edge;
        // the 90deg one from the left. Both layers of the same colour, the first on top.
        let p = in.local + in.half_size;
        let from_bottom = 2.0 * in.half_size.y - p.y;
        let ch = line_coverage(from_bottom, fwidth(from_bottom), in.extra.x, in.extra.y);
        let cv = line_coverage(p.x, fwidth(p.x), in.extra.x, in.extra.y);
        let a = 1.0 - (1.0 - in.fill.a * ch) * (1.0 - in.fill.a * cv);
        color = vec4<f32>(in.fill.rgb, a * inside);
    } else if (in.kind == DOTS) {
        let p = in.local + in.half_size - in.extra.zw;
        let tile = in.extra.xy;
        let c = p - floor(p / tile) * tile - tile * 0.5;
        let r = length(c);
        let fw = max(fwidth(r), 0.0001);
        let solid = in.extra2.x;
        let fade = in.extra2.y;
        let g = 1.0 - clamp((r - solid) / max(fade - solid, fw), 0.0, 1.0);
        color = vec4<f32>(in.fill.rgb, in.fill.a * g * inside);
    } else if (in.kind == RING) {
        let w = in.level * k;
        let outer = rounded_box(in.local, in.half_size + vec2<f32>(w), in.radius + w);
        let o = 1.0 - smoothstep(-aa, aa, outer);
        color = vec4<f32>(in.fill.rgb, in.fill.a * o * (1.0 - inside));
    } else if (in.kind == BORDER) {
        let w = in.level * k;
        let sides = u32(in.extra.x + 0.5);
        let p = in.local + in.half_size;
        let size = 2.0 * in.half_size;
        let inner_d = rounded_box(in.local, in.half_size - vec2<f32>(w), max(in.radius - w, 0.0));
        let band = inside * (1.0 - (1.0 - smoothstep(-aa, aa, inner_d)));
        // Which side a point belongs to: the nearest edge among those drawn.
        var on = 0.0;
        let dt = p.y;
        let dr = size.x - p.x;
        let db = size.y - p.y;
        let dl = p.x;
        let m = min(min(dt, dr), min(db, dl));
        if ((sides & 1u) != 0u && dt <= w) { on = 1.0; }
        if ((sides & 2u) != 0u && dr <= w) { on = 1.0; }
        if ((sides & 4u) != 0u && db <= w) { on = 1.0; }
        if ((sides & 8u) != 0u && dl <= w) { on = 1.0; }
        if (sides == 15u) { on = 1.0; }
        var dash = 1.0;
        if (in.extra.y > 0.0) {
            // Dashes run along each side's own length, starting at its corners.
            var along = 0.0;
            if (m == dt || m == db) { along = p.x; } else { along = p.y; }
            let period = in.extra.y + in.extra.z;
            let u = along - floor(along / period) * period;
            dash = 1.0 - smoothstep(in.extra.y - 0.5, in.extra.y + 0.5, u);
        }
        color = vec4<f32>(in.fill.rgb, in.fill.a * band * on * dash);
    } else if (in.kind == TRIANGLE) {
        let hs = in.half_size;
        let td = triangle_sd(in.local, vec2<f32>(0.0, hs.y), vec2<f32>(-hs.x, -hs.y), vec2<f32>(hs.x, -hs.y));
        let taa = max(fwidth(td), 0.5);
        color = vec4<f32>(in.fill.rgb, in.fill.a * (1.0 - smoothstep(-taa, taa, td)));
    } else if (in.kind == STROKE) {
        let r = length(in.local);
        let half_w = in.extra.x * 0.5;
        let band = 1.0 - smoothstep(-0.5, 0.5, abs(r - in.radius) - half_w);
        var lit = band;
        if (in.level < 1.0) {
            let turn = fract(atan2(in.local.x, -in.local.y) / TAU - in.extra.y + 1.0);
            let along = turn * TAU * in.radius;
            let length_px = in.level * TAU * in.radius;
            var cover = select(0.0, band, along <= length_px);
            if (in.extra.z > 0.5) {
                // Round caps: discs at both ends of the dash.
                let a0 = in.extra.y * TAU;
                let a1 = (in.extra.y + in.level) * TAU;
                let c0 = vec2<f32>(sin(a0), -cos(a0)) * in.radius;
                let c1 = vec2<f32>(sin(a1), -cos(a1)) * in.radius;
                let caps = min(length(in.local - c0), length(in.local - c1)) - half_w;
                cover = max(cover, 1.0 - smoothstep(-0.5, 0.5, caps));
            }
            lit = cover;
        }
        color = vec4<f32>(in.fill.rgb, in.fill.a * lit);
    } else if (in.kind == DOT) {
        let r = length(in.local);
        let full = in.half_size.x;
        let ring_w = in.extra.y * full;
        let behind = 1.0 - smoothstep(-0.6, 0.6, r - full - in.level * k);
        let core = (1.0 - smoothstep(-0.6, 0.6, r - in.extra.x * full)) * step(0.001, in.extra.x);
        let ring = (1.0 - smoothstep(-0.6, 0.6, abs(r - full + ring_w * 0.5) - ring_w * 0.5)) * step(0.001, ring_w);
        color = vec4<f32>(in.fill2.rgb, in.fill2.a * behind);
        color = over(color, vec4<f32>(in.fill.rgb, in.fill.a * max(core, ring)));
    } else {
        let r = length(in.local);
        let outer = min(in.half_size.x, in.half_size.y);
        let ring_w = RING_WIDTH_PX * k;
        let band_sd = abs(r - (outer - ring_w * 0.5)) - ring_w * 0.5;
        let band = 1.0 - smoothstep(-0.6, 0.6, band_sd);
        // Screen y grows down, so clockwise-from-twelve is atan2(x, -y).
        let turn = fract(atan2(in.local.x, -in.local.y) / TAU + 1.0);
        let edge = 0.8 / max(TAU * r, 1.0);
        let lit = 1.0 - smoothstep(in.level - edge, in.level + edge, turn);
        let alpha = mix(0.18, 1.0, lit) * in.fill.a;
        color = vec4<f32>(in.fill.rgb, alpha * band);
    }

    if (in.clip.z > 0.0) {
        let half = in.clip.zw * 0.5;
        let cd = rounded_box(in.clip_position.xy - (in.clip.xy + half), half, in.clip_radius);
        color.a = color.a * (1.0 - smoothstep(-0.5, 0.5, cd));
    }

    var a = color.a * in.alpha;
    var rgb = color.rgb;
    if (in.backdrop.a > 0.0 && a > 0.0001 && a < 0.9999) {
        // The design composites rgba() in sRGB; pick the colour that, blended linearly by the
        // hardware over this backdrop, lands on the sRGB result.
        let want = mix_srgb(in.backdrop.rgb, rgb, a);
        rgb = clamp((want - in.backdrop.rgb * (1.0 - a)) / a, vec3<f32>(0.0), vec3<f32>(1.0));
    }
    if (a < ALPHA_CUTOFF) {
        discard;
    }
    return vec4<f32>(rgb, a);
}
