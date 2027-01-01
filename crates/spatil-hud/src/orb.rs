//! The orb and the card surface it grows into: parameters, uniform and pipeline.

use bytemuck::{Pod, Zeroable};

use spatil_config::{Corner, FocusedOrb, SecondHand, ShellConfig, parse_hex_color};

/// The ambient second hand's tip, 24 of the face's 28 design units.
pub const SECOND_HAND: f32 = 24.0 / 28.0;
/// The face's radius over half the orb's box: r28 in the design's 60-unit viewBox.
pub const FACE: f32 = 28.0 / 30.0;

#[derive(Debug, Clone)]
pub struct OrbParams {
    pub enabled: bool,
    pub corner: Corner,
    pub size: f32,
    pub margin: f32,
    pub idle_ms: f32,
    pub digits: bool,
    pub focused: FocusedOrb,
    pub second_hand: SecondHand,
    pub body_color: [f32; 4],
    pub accent_color: [f32; 4],
    pub palette: OrbPalette,
}

/// The design's fixed colours, in linear light.
#[derive(Debug, Clone)]
pub struct OrbPalette {
    pub ink: [f32; 4],
    pub hand_ink: [f32; 4],
    pub dark: [f32; 4],
    pub amber: [f32; 4],
    /// The last warning.
    pub red: [f32; 4],
    pub quiet: [f32; 4],
    pub deep: [f32; 4],
    pub face_hover: [f32; 4],
    pub face_ambient: [f32; 4],
    pub hand_ambient: [f32; 4],
    pub card_fill: [f32; 4],
    pub card_highlight: [f32; 4],
}

impl OrbPalette {
    /// The hover and ambient faces are the design's hexes for its own `#12161C`, scaled with
    /// whatever `orb_color` is set to.
    fn new(body: [f32; 4]) -> Self {
        let rest = parse_hex_color("#12161C");
        let follow = |hex: &str| {
            let c = parse_hex_color(hex);
            std::array::from_fn(|i| if i == 3 { 1.0 } else { c[i] * body[i] / rest[i].max(1e-4) })
        };
        Self {
            face_hover: follow("#1A1F27"),
            face_ambient: follow("#0C0E12"),
            hand_ambient: parse_hex_color("#D7E3F2"),
            card_fill: parse_hex_color("#171B22"),
            // rgba(255,255,255,.06) over #171B22, composited in sRGB.
            card_highlight: parse_hex_color("#25292F"),
            ink: parse_hex_color("#F2F4F8"),
            hand_ink: parse_hex_color("#F3F5F8"),
            dark: parse_hex_color("#0B0D10"),
            amber: parse_hex_color("#F5A524"),
            red: parse_hex_color("#FF6369"),
            quiet: parse_hex_color("#9AA3AF"),
            // The crown's placeholder art, until real art loads.
            deep: parse_hex_color("#C2703D"),
        }
    }
}

impl OrbParams {
    pub fn from_config(shell: &ShellConfig) -> Self {
        let corner = Corner::parse(&shell.orb_corner).unwrap_or_else(|| {
            tracing::warn!(
                "unknown orb_corner {:?}; falling back to bottom_right",
                shell.orb_corner
            );
            Corner::BottomRight
        });
        let focused = FocusedOrb::parse(&shell.focused_orb).unwrap_or_else(|| {
            tracing::warn!("unknown focused_orb {:?}; falling back to rim", shell.focused_orb);
            FocusedOrb::default()
        });
        let second_hand = SecondHand::parse(&shell.second_hand).unwrap_or_else(|| {
            tracing::warn!("unknown second_hand {:?}; falling back to ticks", shell.second_hand);
            SecondHand::default()
        });
        Self {
            enabled: shell.orb_enabled,
            corner,
            size: shell.orb_size.max(1.0),
            margin: shell.orb_margin.max(0.0),
            idle_ms: shell.idle_ms as f32,
            digits: shell.orb_clock.eq_ignore_ascii_case("digital"),
            focused,
            second_hand,
            body_color: parse_hex_color(&shell.orb_color),
            accent_color: parse_hex_color(&shell.accent),
            palette: OrbPalette::new(parse_hex_color(&shell.orb_color)),
        }
    }
}

/// The parent panel receded behind the card during depth navigation.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Band {
    pub rect: [f32; 4],
    pub alpha: f32,
    pub fill: [f32; 4],
    pub highlight: [f32; 4],
}

#[repr(C)]
#[derive(Copy, Clone, Pod, Zeroable)]
pub struct OrbUniform {
    pub rect: [f32; 4],
    pub screen: [f32; 4],
    pub body_color: [f32; 4],
    pub accent_color: [f32; 4],
    pub card: [f32; 4],
    pub seconds_of_day: f32,
    pub open: f32,
    pub hover: f32,
    pub ambient: f32,
    pub hand: f32,
    pub dial: f32,
    pub warn: f32,
    pub pad: f32,
    pub shape: [f32; 4],
    pub agent_a: [f32; 4],
    pub agent_b: [f32; 4],
    pub agent_c: [f32; 4],
    pub marks: [[f32; 4]; 3],
    pub ink: [f32; 4],
    pub hand_ink: [f32; 4],
    pub dark: [f32; 4],
    pub amber: [f32; 4],
    pub quiet: [f32; 4],
    pub deep: [f32; 4],
    pub crown: [f32; 4],
    pub crown_art: [f32; 4],
    pub crown_style: [f32; 4],
    pub strip: [f32; 4],
    pub strip_style: [f32; 4],
    pub strip_color: [f32; 4],
    pub strip_art: [f32; 4],
    pub glyphs: [f32; 4],
    pub line: [f32; 4],
    pub surface: [f32; 4],
    pub face_hover: [f32; 4],
    pub face_ambient: [f32; 4],
    pub hand_ambient: [f32; 4],
    pub card_fill: [f32; 4],
    pub card_highlight: [f32; 4],
    pub band: [f32; 4],
    pub band_style: [f32; 4],
    pub band_fill: [f32; 4],
    pub band_highlight: [f32; 4],
    pub level: [f32; 4],
    pub small: [f32; 4],
    /// The arc at six.
    pub warn_color: [f32; 4],
}

pub struct OrbPipeline {
    pub pipeline: wgpu::RenderPipeline,
    pub uniform_buffer: wgpu::Buffer,
    pub uniform_bind_group: wgpu::BindGroup,
    layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
}

impl OrbPipeline {
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue, surface_format: wgpu::TextureFormat) -> Self {
        let shader = device.create_shader_module(wgpu::include_wgsl!("shaders/orb.wgsl"));

        let uniform_bind_group_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("orb uniform bind group layout"),
                entries: &[
                    wgpu::BindGroupLayoutEntry {
                        binding: 0,
                        visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Uniform,
                            has_dynamic_offset: false,
                            min_binding_size: None,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 1,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: true },
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 2,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                        count: None,
                    },
                ],
            });

        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("orb pipeline layout"),
            bind_group_layouts: &[Some(&uniform_bind_group_layout)],
            immediate_size: 0,
        });

        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("orb pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                buffers: &[],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: surface_format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: Some(false),
                depth_compare: Some(wgpu::CompareFunction::Always),
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });

        let uniform_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("orb uniform buffer"),
            size: std::mem::size_of::<OrbUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("orb art sampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let blank = art_texture(device, queue, 1, 1, &[0, 0, 0, 0]);
        let uniform_bind_group =
            bind_group(device, &uniform_bind_group_layout, &uniform_buffer, &blank, &sampler);

        Self {
            pipeline,
            uniform_buffer,
            uniform_bind_group,
            layout: uniform_bind_group_layout,
            sampler,
        }
    }

    /// Replaces the album art the crown and strip sample; `None` leaves an empty slot.
    pub fn set_art(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, art: Option<(u32, u32, &[u8])>) {
        let texture = match art {
            Some((w, h, bgra)) if w > 0 && h > 0 && bgra.len() >= (w * h * 4) as usize => {
                art_texture(device, queue, w, h, bgra)
            }
            _ => art_texture(device, queue, 1, 1, &[0, 0, 0, 0]),
        };
        self.uniform_bind_group =
            bind_group(device, &self.layout, &self.uniform_buffer, &texture, &self.sampler);
    }
}

fn art_texture(device: &wgpu::Device, queue: &wgpu::Queue, width: u32, height: u32, bgra: &[u8]) -> wgpu::Texture {
    let size = wgpu::Extent3d { width, height, depth_or_array_layers: 1 };
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("orb art"),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Bgra8UnormSrgb,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    queue.write_texture(
        texture.as_image_copy(),
        &bgra[..(width * height * 4) as usize],
        wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(width * 4), rows_per_image: Some(height) },
        size,
    );
    texture
}

fn bind_group(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    uniform: &wgpu::Buffer,
    art: &wgpu::Texture,
    sampler: &wgpu::Sampler,
) -> wgpu::BindGroup {
    let view = art.create_view(&wgpu::TextureViewDescriptor::default());
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("orb bind group"),
        layout,
        entries: &[
            wgpu::BindGroupEntry { binding: 0, resource: uniform.as_entire_binding() },
            wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&view) },
            wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(sampler) },
        ],
    })
}

// ── the idle flight: the cursor glides onto the orb and becomes its second hand ──

const TAU: f32 = std::f32::consts::TAU;
const HANDOFF: f32 = 0.72;

fn ease(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn ramp(v: f32, lo: f32, hi: f32) -> f32 {
    ((v - lo) / (hi - lo)).clamp(0.0, 1.0)
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Flight {
    pub cursor_pos: (f32, f32),
    pub arrow_alpha: f32,
    pub arrow_angle: f32,
    pub arrow_shrink: f32,
    pub hand: f32,
    pub hide_real_cursor: bool,
}

/// The idle cursor's flight onto the orb at `ambient` (0 active, 1 fully idle): it travels to the
/// second hand's tip, then hands over to the hand.
pub fn flight_pose(
    ambient: f32,
    pointer: (f32, f32),
    orb_centre: (f32, f32),
    orb_radius: f32,
    second_angle: f32,
) -> Flight {
    let a = ambient.clamp(0.0, 1.0);
    let travel = ease(ramp(a, 0.0, HANDOFF));
    let hand = ease(ramp(a, HANDOFF, 1.0));

    let reach = SECOND_HAND * orb_radius;
    let tip = (
        orb_centre.0 + second_angle.sin() * reach,
        orb_centre.1 - second_angle.cos() * reach,
    );

    let shortest = if second_angle > std::f32::consts::PI {
        second_angle - TAU
    } else {
        second_angle
    };

    Flight {
        cursor_pos: (
            pointer.0 + (tip.0 - pointer.0) * travel,
            pointer.1 + (tip.1 - pointer.1) * travel,
        ),
        arrow_alpha: 1.0 - hand,
        arrow_angle: shortest * travel,
        arrow_shrink: 1.0 - 0.45 * hand,
        hand,
        hide_real_cursor: a > 0.001,
    }
}

#[cfg(test)]
#[path = "tests/orb.rs"]
mod tests;
