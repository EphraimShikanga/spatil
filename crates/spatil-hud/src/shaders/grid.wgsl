struct GridUniform {
    inv_view_proj: mat4x4<f32>,
    light_view_proj: mat4x4<f32>,
    view_proj: mat4x4<f32>,
    camera_eye: vec4<f32>,
    grid_color: vec4<f32>,
    void_color: vec4<f32>,
    axis_color: vec4<f32>,
    plumb: vec4<f32>,
    grid_extent: f32,
    grid_level: f32,
    grid_spacing: f32,
    fog_density: f32,
    enable_shadows: f32,
    opacity: f32,
};

@group(0) @binding(0)
var<uniform> grid: GridUniform;

@group(1) @binding(0)
var shadow_map: texture_depth_2d;
@group(1) @binding(1)
var shadow_sampler: sampler_comparison;

struct VertexOutput {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) ndc: vec2<f32>,
};

// Full-screen triangle at Z=1.0 (far plane); LessEqual depth lets windows win.
@vertex
fn vs_main(@builtin(vertex_index) in_vertex_index: u32) -> VertexOutput {
    let uv = vec2<f32>(
        f32((in_vertex_index << 1u) & 2u),
        f32(in_vertex_index & 2u),
    );
    var out: VertexOutput;
    let ndc = uv * 2.0 - 1.0;
    out.clip_position = vec4<f32>(ndc, 1.0, 1.0);
    out.ndc = ndc;
    return out;
}

// Light reaching a floor point: 0 = shadowed, 1 = lit. Outside the frustum = lit.
// The Level variant takes no derivatives, so it may run where pixels disagree.
fn floor_shadow(world_pos: vec3<f32>) -> f32 {
    let light_clip = grid.light_view_proj * vec4<f32>(world_pos, 1.0);
    let proj = light_clip.xyz / light_clip.w;
    let uv = vec2<f32>(proj.x * 0.5 + 0.5, proj.y * -0.5 + 0.5);
    // 0.002 bias against self-shadow acne.
    let lit = textureSampleCompareLevel(shadow_map, shadow_sampler, uv, proj.z - 0.002);
    // The map follows the eye: shadows fade in at its edge instead of popping.
    let border = max(abs(proj.x), abs(proj.y));
    let faded = mix(lit, 1.0, smoothstep(0.8, 1.0, border));
    return select(faded, 1.0, border >= 1.0 || proj.z > 1.0 || grid.enable_shadows < 0.5);
}

struct FragmentOutput {
    @location(0) color: vec4<f32>,
    @builtin(frag_depth) depth: f32,
};

@fragment
fn fs_main(in: VertexOutput) -> FragmentOutput {
    // World-space camera ray via the inverse view-projection (near z=0, far z=1).
    let near_h = grid.inv_view_proj * vec4<f32>(in.ndc, 0.0, 1.0);
    let far_h = grid.inv_view_proj * vec4<f32>(in.ndc, 1.0, 1.0);
    let near = near_h.xyz / near_h.w;
    let far = far_h.xyz / far_h.w;
    let origin = grid.camera_eye.xyz;
    let dir = normalize(far - near);

    // Intersect the horizontal floor plane at Y = grid_level. Every pixel computes a hit and
    // the misses are chosen at the end: WebGPU allows `fwidth` only in uniform control flow.
    let parallel = abs(dir.y) < 1e-6;
    let t = (grid.grid_level - origin.y) / select(dir.y, 1e-6, parallel);
    let hit = origin + t * dir;

    // fwidth keeps the lines ~1px wide at any depth.
    let coord = hit.xz / grid.grid_spacing;
    let deriv = fwidth(coord);
    let line_dist = abs(fract(coord - 0.5) - 0.5) / deriv;
    let grid_i = 1.0 - min(min(line_dist.x, line_dist.y), 1.0);

    var color = mix(grid.void_color.rgb, grid.grid_color.rgb, grid_i);
    color *= mix(0.4, 1.0, floor_shadow(hit));

    // Exponential fog fades the grid into the void with distance.
    let cam_dist = length(hit - origin);
    let fog = exp(-grid.fog_density * cam_dist);
    color = mix(grid.void_color.rgb, color, fog);

    // The floor goes wherever the eye goes: it reaches `grid_extent` around the eye and fades
    // out over its last 40%, so it never ends in a hard edge.
    let reach = length(hit.xz - origin.xz);
    let edge = 1.0 - smoothstep(0.6 * grid.grid_extent, grid.grid_extent, reach);
    color = mix(grid.void_color.rgb, color, edge);

    let miss = parallel || t <= 0.0 || reach > grid.grid_extent;
    var out: FragmentOutput;
    out.color = vec4<f32>(select(color, grid.void_color.rgb, miss), grid.opacity);
    out.depth = 1.0;

    // The plumb line: a vertical hairline from a dragged window's lowest edge to the floor,
    // at its real depth so windows in front hide it and windows behind don't.
    let flat_dir = dir.xz;
    let flat_len = max(length(flat_dir), 1e-6);
    let rel = grid.plumb.xy - origin.xz;
    let along = dot(rel, flat_dir / flat_len);
    let across = abs(rel.x * flat_dir.y - rel.y * flat_dir.x) / flat_len;
    let t_line = along / flat_len;
    let y_line = origin.y + t_line * dir.y;
    let pixel = max(length(fwidth(dir)) * t_line, 1e-6);
    let on_line = grid.plumb.w > 0.5 && along > 0.0 && y_line >= grid.grid_level && y_line <= grid.plumb.z;
    let line = select(0.0, 1.0 - clamp(across / pixel - 0.5, 0.0, 1.0), on_line);
    if (line > 0.5) {
        let clip = grid.view_proj * vec4<f32>(grid.plumb.x, y_line, grid.plumb.y, 1.0);
        out.depth = clamp(clip.z / clip.w, 0.0, 1.0);
    }
    let line_color = mix(grid.grid_color.rgb, vec3<f32>(1.0), 0.45);
    out.color = vec4<f32>(mix(out.color.rgb, line_color, 0.8 * line), grid.opacity);
    return out;
}
