struct GapLine {
    // The path, a round-cornered rectangle, in pixels.
    rect: vec4<f32>,
    // The stretch's two ends.
    ends: vec4<f32>,
    color: vec4<f32>,
    // from, length, the whole way round, half the line's width
    stretch: vec4<f32>,
    // width, height, the path's corner radius, 0
    screen: vec4<f32>,
};

@group(0) @binding(0)
var<uniform> gap_line: GapLine;

const QUARTER: f32 = 1.57079632679;

struct VertexOutput {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) pixel: vec2<f32>,
};

// One band for each side of the screen: the middle, which the line never crosses, isn't shaded.
@vertex
fn vs_main(@builtin(vertex_index) index: u32) -> VertexOutput {
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(0.0, 0.0), vec2<f32>(1.0, 0.0), vec2<f32>(0.0, 1.0),
        vec2<f32>(1.0, 0.0), vec2<f32>(1.0, 1.0), vec2<f32>(0.0, 1.0),
    );
    let out_by = gap_line.stretch.w + 1.0;
    let deep = gap_line.screen.z + out_by;
    let lo = gap_line.rect.xy - vec2<f32>(out_by);
    let hi = gap_line.rect.xy + gap_line.rect.zw + vec2<f32>(out_by);
    var a = lo;
    var b = hi;
    switch (index / 6u) {
        case 0u: { b.y = lo.y + out_by + deep; }
        case 1u: { a.y = hi.y - out_by - deep; }
        case 2u: { a.y = lo.y + out_by + deep; b = vec2<f32>(lo.x + out_by * 2.0, hi.y - out_by - deep); }
        default: { a = vec2<f32>(hi.x - out_by * 2.0, lo.y + out_by + deep); b.y = hi.y - out_by - deep; }
    }
    let pixel = mix(a, b, corners[index % 6u]);
    var out: VertexOutput;
    out.clip_position = vec4<f32>(
        pixel.x / max(gap_line.screen.x, 1.0) * 2.0 - 1.0,
        1.0 - pixel.y / max(gap_line.screen.y, 1.0) * 2.0,
        0.0,
        1.0,
    );
    out.pixel = pixel;
    return out;
}

// How far along the path the point of it nearest `p` is, and how far off it `p` is.
fn nearest(p: vec2<f32>) -> vec2<f32> {
    let r = gap_line.screen.z;
    let half = gap_line.rect.zw * 0.5;
    let q = p - gap_line.rect.xy - half;
    let straight = half - vec2<f32>(r);
    let side = straight * 2.0;
    let bend = QUARTER * r;
    let past = abs(q) - straight;
    if (past.x > 0.0 && past.y > 0.0) {
        let turn = atan2(past.x, past.y) * r;
        let off = abs(length(past) - r);
        if (q.x > 0.0 && q.y < 0.0) { return vec2<f32>(side.x + turn, off); }
        if (q.x > 0.0) { return vec2<f32>(side.x + side.y + 2.0 * bend - turn, off); }
        if (q.y > 0.0) { return vec2<f32>(2.0 * side.x + side.y + 2.0 * bend + turn, off); }
        return vec2<f32>(2.0 * (side.x + side.y) + 4.0 * bend - turn, off);
    }
    let off = vec2<f32>(abs(abs(q.x) - half.x), abs(abs(q.y) - half.y));
    if (off.y < off.x) {
        if (q.y < 0.0) { return vec2<f32>(q.x + straight.x, off.y); }
        return vec2<f32>(side.x + side.y + 2.0 * bend + straight.x - q.x, off.y);
    }
    if (q.x > 0.0) { return vec2<f32>(side.x + bend + q.y + straight.y, off.x); }
    return vec2<f32>(2.0 * side.x + side.y + 3.0 * bend + straight.y - q.y, off.x);
}

@fragment
fn fs_main(in: VertexOutput) -> @location(0) vec4<f32> {
    let round = gap_line.stretch.z;
    let near = nearest(in.pixel);
    let along = near.x - gap_line.stretch.x;
    let into = along - floor(along / round) * round;
    var off = min(distance(in.pixel, gap_line.ends.xy), distance(in.pixel, gap_line.ends.zw));
    if (into <= gap_line.stretch.y) {
        off = near.y;
    }
    let cover = clamp(gap_line.stretch.w - off + 0.5, 0.0, 1.0);
    if (cover <= 0.0) {
        discard;
    }
    return vec4<f32>(gap_line.color.rgb, gap_line.color.a * cover);
}
