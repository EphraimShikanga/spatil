use spatil_config::{Aether, Input, Strata, parse_hex_color};
use spatil_hud::tone::Tone;

/// How far the world darkens behind a spotlit window.
const BACKDROP_DIM: f32 = 0.55;

pub struct InteractionParams {
    pub focus_border_color: [f32; 4],
    pub focus_border_width: f32,
    pub backdrop_dim_color: [f32; 4],
    /// How dark what isn't chosen gets while you choose.
    pub choice_dim: f32,
}

impl InteractionParams {
    /// With the accent of the `Look` this thread wears.
    pub fn from_config(input: &Input) -> Self {
        let dim = parse_hex_color(&input.backdrop_dim_color);
        Self {
            focus_border_color: input.border_color().unwrap_or_else(|| Tone::AccentLine.rgba()),
            focus_border_width: if input.focus_border_enabled {
                input.focus_border_width.max(0.0)
            } else {
                0.0
            },
            backdrop_dim_color: [dim[0], dim[1], dim[2], BACKDROP_DIM],
            choice_dim: input.choice_dim,
        }
    }
}

pub struct StrataParams {
    pub grid_color: [f32; 4],
    pub void_color: [f32; 4],
    pub axis_color: [f32; 4],
    pub light_position: [f32; 3],
    pub grid_spacing: f32,
    pub grid_extent: f32,
    pub grid_level: f32,
    pub fog_density: f32,
    pub enable_shadows: bool,
}

impl StrataParams {
    pub fn from_config(strata: &Strata) -> Self {
        Self {
            grid_color: parse_hex_color(&strata.grid_color),
            void_color: parse_hex_color(&strata.void_color),
            axis_color: parse_hex_color(&strata.axis_color),
            light_position: strata.light_position,
            grid_spacing: strata.grid_spacing,
            grid_extent: strata.grid_extent,
            grid_level: strata.grid_level,
            fog_density: strata.fog_density,
            enable_shadows: strata.enable_shadows,
        }
    }
}

pub struct AetherParams {
    pub void_color: [f32; 4],
    pub particle_color: [f32; 4],
    pub glass_tint: [f32; 4],
    pub glass_alpha: f32,
    pub particle_size: f32,
    pub fog_density: f32,
    pub field: [f32; 3],
    pub particle_count: u32,
}

impl AetherParams {
    pub fn from_config(aether: &Aether) -> Self {
        Self {
            void_color: parse_hex_color(&aether.void_color),
            particle_color: particle_color(aether),
            glass_tint: glass_tint(aether),
            glass_alpha: aether.glass_alpha,
            particle_size: aether.particle_size,
            fog_density: aether.fog_density,
            field: [aether.field_width, aether.field_height, aether.field_depth],
            particle_count: aether.particle_count,
        }
    }
}

fn glass_tint(aether: &Aether) -> [f32; 4] {
    let rgb = parse_hex_color(&aether.glass_tint);
    [rgb[0], rgb[1], rgb[2], aether.glass_tint_strength]
}

fn particle_color(aether: &Aether) -> [f32; 4] {
    let c = parse_hex_color(&aether.particle_color);
    [c[0], c[1], c[2], aether.particle_opacity]
}


#[cfg(test)]
#[path = "../tests/renderer/scene_params.rs"]
mod tests;
