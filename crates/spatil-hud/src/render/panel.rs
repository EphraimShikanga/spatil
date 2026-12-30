use bytemuck::{Pod, Zeroable};
use wgpu::util::DeviceExt;

#[repr(C)]
#[derive(Copy, Clone, Pod, Zeroable)]
pub struct PanelUniform {
    pub screen: [f32; 4],
    pub fill: [f32; 4],
    pub notch: [f32; 4],
    pub tint: [f32; 4],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PanelKind {
    /// A raised surface (menu, tooltip): enamel fill and a drop shadow.
    Surface = 0,
    /// The highlighted menu row.
    Highlight = 1,
    /// A hairline separator.
    Rule = 2,
    /// A flat rounded shape in the instance's own colour: tiles, chips, badges.
    Fill = 3,
    /// A 2.5px stroke of radius `params[0]` about the rect's centre, from twelve clockwise
    /// to `level`, butt-capped: one layer of the level ring.
    Arc = 5,
    /// `box-shadow: inset dx dy 0 spread`: a band `level` px wide just inside the edge, the
    /// shape shifted by `extra.xy`.
    Outline = 6,
    /// `box-shadow` blur `level`: a Gaussian (sigma = blur / 2) of the rounded rect.
    Drop = 7,
    /// `linear-gradient(angle, color stop0, color2 stop1)`, mixed in sRGB.
    Gradient = 8,
    /// `repeating-linear-gradient` lines along both axes: period `extra.x`, width `extra.y`.
    Grid = 9,
    /// A `radial-gradient` dot lattice: tile `extra.xy`, offset `extra.zw`, radii `extra2.xy`.
    Dots = 10,
    /// `box-shadow: 0 0 0 level`: a ring `level` px wide just outside the edge.
    Ring = 11,
    /// CSS borders `level` px wide on the sides in `extra.x` (bits top, right, bottom, left);
    /// dashed when `extra.y` > 0 (dash length), gap `extra.z`.
    Border = 12,
    /// An arc stroke of width `extra.x` and radius `params[0]`, from `extra.y` turns clockwise
    /// from twelve for `level` turns, with round caps when `extra.z` > 0.
    Stroke = 13,
    /// `clip-path: polygon(50% 100%, 0 0, 100% 0)`: a triangle on the rect's top edge with
    /// its apex at the bottom centre.
    Triangle = 14,
    /// A [`Dot`]: a core and a ring round it, on a dark disc.
    Dot = 15,
}

#[repr(C)]
#[derive(Copy, Clone, Pod, Zeroable, Debug, PartialEq)]
pub struct PanelInstance {
    pub rect: [f32; 4],
    pub params: [f32; 4],
    pub color: [f32; 4],
    pub color2: [f32; 4],
    pub extra: [f32; 4],
    pub extra2: [f32; 4],
    /// Screen-space clip rect; `clip[2] <= 0` means none.
    pub clip: [f32; 4],
    /// Clip corner radius in `[0]`.
    pub clip_radius: [f32; 4],
    /// A flat backdrop this translucent shape composites over in sRGB, as a browser does;
    /// alpha 0 means blend as is.
    pub backdrop: [f32; 4],
    /// Rows of the homography taking local rect coordinates to screen pixels.
    pub h0: [f32; 4],
    pub h1: [f32; 4],
    pub h2: [f32; 4],
}

pub const IDENTITY: [[f32; 3]; 3] = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];

impl PanelInstance {
    const ATTRIBS: [wgpu::VertexAttribute; 12] = wgpu::vertex_attr_array![
        0 => Float32x4, 1 => Float32x4, 2 => Float32x4, 3 => Float32x4, 4 => Float32x4, 5 => Float32x4,
        6 => Float32x4, 7 => Float32x4, 8 => Float32x4, 9 => Float32x4, 10 => Float32x4, 11 => Float32x4
    ];

    fn layout() -> wgpu::VertexBufferLayout<'static> {
        wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<PanelInstance>() as wgpu::BufferAddress,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &Self::ATTRIBS,
        }
    }

    fn base(rect: [f32; 4], radius: f32, kind: PanelKind, level: f32, color: [f32; 4]) -> Self {
        Self {
            rect,
            params: [radius, 1.0, kind as u8 as f32, level],
            color,
            color2: [0.0; 4],
            extra: [0.0; 4],
            extra2: [0.0; 4],
            clip: [0.0; 4],
            clip_radius: [0.0; 4],
            backdrop: [0.0; 4],
            h0: [1.0, 0.0, 0.0, 0.0],
            h1: [0.0, 1.0, 0.0, 0.0],
            h2: [0.0, 0.0, 1.0, 0.0],
        }
    }

    pub fn new(rect: [f32; 4], radius: f32, alpha: f32, kind: PanelKind) -> Self {
        let mut p = Self::base(rect, radius, kind, 0.0, [0.0; 4]);
        p.params[1] = alpha;
        p
    }

    pub fn arc(rect: [f32; 4], radius: f32, level: f32, color: [f32; 4]) -> Self {
        Self::base(rect, radius, PanelKind::Arc, level, color)
    }

    pub fn outline(rect: [f32; 4], radius: f32, width: f32, color: [f32; 4]) -> Self {
        Self::base(rect, radius, PanelKind::Outline, width, color)
    }

    /// `box-shadow: inset dx dy 0 spread color`.
    pub fn inset(rect: [f32; 4], radius: f32, dx: f32, dy: f32, spread: f32, color: [f32; 4]) -> Self {
        let mut p = Self::base(rect, radius, PanelKind::Outline, spread, color);
        p.extra = [dx, dy, 0.0, 0.0];
        p
    }

    /// The shadow of a rounded rect already offset to where it falls, blur `blur` px.
    pub fn drop(rect: [f32; 4], radius: f32, blur: f32, color: [f32; 4]) -> Self {
        Self::base(rect, radius, PanelKind::Drop, blur, color)
    }

    /// `box-shadow: dx dy blur color` of a rounded rect.
    pub fn shadow(rect: [f32; 4], radius: f32, dx: f32, dy: f32, blur: f32, color: [f32; 4]) -> Self {
        Self::drop([rect[0] + dx, rect[1] + dy, rect[2], rect[3]], radius, blur, color)
    }

    pub fn fill(rect: [f32; 4], radius: f32, color: [f32; 4]) -> Self {
        Self::base(rect, radius, PanelKind::Fill, 0.0, color)
    }

    /// `linear-gradient(<angle>deg, from stop0, to stop1)`; stops as fractions.
    pub fn gradient(rect: [f32; 4], radius: f32, angle: f32, from: [f32; 4], to: [f32; 4], stops: [f32; 2]) -> Self {
        let mut p = Self::base(rect, radius, PanelKind::Gradient, 0.0, from);
        p.color2 = to;
        p.extra = [angle, stops[0], stops[1], 0.0];
        p
    }

    /// Two `repeating-linear-gradient`s (0 and 90 degrees) of `width` px lines every `period` px.
    pub fn grid(rect: [f32; 4], radius: f32, period: f32, width: f32, color: [f32; 4]) -> Self {
        let mut p = Self::base(rect, radius, PanelKind::Grid, 0.0, color);
        p.extra = [period, width, 0.0, 0.0];
        p
    }

    /// One `radial-gradient(circle, color 0 r0, transparent r1)` lattice of `tile` at `offset`.
    pub fn dots(rect: [f32; 4], tile: [f32; 2], offset: [f32; 2], radii: [f32; 2], color: [f32; 4]) -> Self {
        let mut p = Self::base(rect, 0.0, PanelKind::Dots, 0.0, color);
        p.extra = [tile[0], tile[1], offset[0], offset[1]];
        p.extra2 = [radii[0], radii[1], 0.0, 0.0];
        p
    }

    /// `box-shadow: 0 0 0 width color` outside a rounded rect of `radius`.
    pub fn ring(rect: [f32; 4], radius: f32, width: f32, color: [f32; 4]) -> Self {
        Self::base(rect, radius, PanelKind::Ring, width, color)
    }

    /// CSS borders on `sides` (top 1, right 2, bottom 4, left 8); `dash` = (dash, gap) or none.
    pub fn border(rect: [f32; 4], radius: f32, width: f32, sides: u8, dash: Option<(f32, f32)>, color: [f32; 4]) -> Self {
        let mut p = Self::base(rect, radius, PanelKind::Border, width, color);
        let (d, g) = dash.unwrap_or((0.0, 0.0));
        p.extra = [sides as f32, d, g, 0.0];
        p
    }

    /// An SVG circle stroke of `width` about the rect's centre at `radius`, `from` turns past
    /// twelve for `length` turns, round-capped when `round`.
    pub fn stroke(rect: [f32; 4], radius: f32, width: f32, from: f32, length: f32, round: bool, color: [f32; 4]) -> Self {
        let mut p = Self::base(rect, radius, PanelKind::Stroke, length, color);
        p.extra = [width, from, round as u8 as f32, 0.0];
        p
    }

    pub fn triangle(rect: [f32; 4], color: [f32; 4]) -> Self {
        Self::base(rect, 0.0, PanelKind::Triangle, 0.0, color)
    }

    /// `dot` with its middle at `centre`.
    pub fn dot(centre: [f32; 2], dot: Dot) -> Self {
        let rect = [centre[0] - dot.size * 0.5, centre[1] - dot.size * 0.5, dot.size, dot.size];
        let mut p = Self::base(rect, dot.size * 0.5, PanelKind::Dot, dot.edge, dot.color);
        p.color2 = dot.behind;
        p.extra = [dot.core, dot.ring, 0.0, 0.0];
        p
    }

    pub fn alpha(mut self, alpha: f32) -> Self {
        self.params[1] *= alpha;
        self
    }

    /// Clipped to a rounded rect on screen (logical px).
    pub fn clipped(mut self, rect: [f32; 4], radius: f32) -> Self {
        self.clip = rect;
        self.clip_radius = [radius, 0.0, 0.0, 0.0];
        self
    }

    /// Composited over `backdrop` in sRGB, as the design's `rgba()` is.
    pub fn over(mut self, backdrop: [f32; 4]) -> Self {
        self.backdrop = [backdrop[0], backdrop[1], backdrop[2], 1.0];
        self
    }

    /// Drawn in a plane: `h` takes local rect coordinates (logical px) to the screen.
    pub fn projected(mut self, h: [[f32; 3]; 3]) -> Self {
        self.h0 = [h[0][0], h[0][1], h[0][2], 0.0];
        self.h1 = [h[1][0], h[1][1], h[1][2], 0.0];
        self.h2 = [h[2][0], h[2][1], h[2][2], 0.0];
        self
    }

    pub fn homography(&self) -> [[f32; 3]; 3] {
        [
            [self.h0[0], self.h0[1], self.h0[2]],
            [self.h1[0], self.h1[1], self.h1[2]],
            [self.h2[0], self.h2[1], self.h2[2]],
        ]
    }

    /// The same plate in HUD pixels.
    pub fn scaled(&self, k: f32) -> Self {
        let mut p = *self;
        p.rect = p.rect.map(|v| v * k);
        p.params[0] *= k;
        p.clip = p.clip.map(|v| v * k);
        p.clip_radius[0] *= k;
        match self.kind() {
            Some(PanelKind::Grid) => {
                p.extra[0] *= k;
                p.extra[1] *= k;
            }
            Some(PanelKind::Dots) => {
                p.extra = p.extra.map(|v| v * k);
                p.extra2[0] *= k;
                p.extra2[1] *= k;
            }
            Some(PanelKind::Outline) => {
                p.extra[0] *= k;
                p.extra[1] *= k;
            }
            Some(PanelKind::Border) => {
                p.extra[1] *= k;
                p.extra[2] *= k;
            }
            Some(PanelKind::Stroke) => p.extra[0] *= k,
            _ => {}
        }
        // Local and screen coordinates both scale: H' = S·H·S⁻¹.
        let h = self.homography();
        if h != IDENTITY {
            let mut s = h;
            s[0][2] *= k;
            s[1][2] *= k;
            s[2][0] /= k;
            s[2][1] /= k;
            p = p.projected(s);
        }
        p
    }

    pub fn kind(&self) -> Option<PanelKind> {
        use PanelKind::*;
        [Surface, Highlight, Rule, Fill, Arc, Outline, Drop, Gradient, Grid, Dots, Ring, Border, Stroke, Triangle, Dot]
            .into_iter()
            .find(|k| *k as u8 as f32 == self.params[2])
    }
}

/// Every round sign: only its size, its colours and these shares change.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Dot {
    /// Across, without the edge.
    pub size: f32,
    pub color: [f32; 4],
    /// How much of the size the filled middle takes: 1 is a plain dot, 0 is hollow.
    pub core: f32,
    /// How thick the ring is, as a share of the radius: 0 is none.
    pub ring: f32,
    /// The disc behind it, `edge` pixels larger all round.
    pub behind: [f32; 4],
    pub edge: f32,
}

impl Dot {
    pub fn plain(size: f32, color: [f32; 4]) -> Self {
        Self { size, color, core: 1.0, ring: 0.0, behind: [0.0; 4], edge: 0.0 }
    }

    pub fn ringed(size: f32, color: [f32; 4]) -> Self {
        Self { core: 0.5, ring: 0.23, ..Self::plain(size, color) }
    }

    pub fn hollow(size: f32, color: [f32; 4]) -> Self {
        Self { core: 0.0, ring: 0.34, ..Self::plain(size, color) }
    }

    /// On a disc of `color`, which shows between the middle and the ring too.
    pub fn on(self, color: [f32; 4], edge: f32) -> Self {
        Self { behind: color, edge, ..self }
    }
}

pub struct PanelPipeline {
    pub pipeline: wgpu::RenderPipeline,
    pub uniform_buffer: wgpu::Buffer,
    pub uniform_bind_group: wgpu::BindGroup,
    pub instances: wgpu::Buffer,
    pub capacity: usize,
}

impl PanelPipeline {
    pub fn new(device: &wgpu::Device, surface_format: wgpu::TextureFormat) -> Self {
        let shader = device.create_shader_module(wgpu::include_wgsl!("../shaders/panel.wgsl"));

        let uniform_bind_group_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("panel uniform bind group layout"),
                entries: &[wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                }],
            });

        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("panel pipeline layout"),
            bind_group_layouts: &[Some(&uniform_bind_group_layout)],
            immediate_size: 0,
        });

        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("panel pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                buffers: &[Some(PanelInstance::layout())],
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
            label: Some("panel uniform buffer"),
            size: std::mem::size_of::<PanelUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let uniform_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("panel uniform bind group"),
            layout: &uniform_bind_group_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform_buffer.as_entire_binding(),
            }],
        });

        let capacity = 16;
        let instances = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("panel instance buffer"),
            contents: bytemuck::cast_slice(&vec![PanelInstance::zeroed(); capacity]),
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        });

        Self {
            pipeline,
            uniform_buffer,
            uniform_bind_group,
            instances,
            capacity,
        }
    }

    pub fn upload(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, data: &[PanelInstance]) {
        if data.is_empty() {
            return;
        }
        if data.len() > self.capacity {
            self.capacity = data.len().next_power_of_two();
            self.instances = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("panel instance buffer"),
                contents: bytemuck::cast_slice(&vec![PanelInstance::zeroed(); self.capacity]),
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            });
        }
        queue.write_buffer(&self.instances, 0, bytemuck::cast_slice(data));
    }
}

#[cfg(test)]
#[path = "../tests/render/panel.rs"]
mod tests;
