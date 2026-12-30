//! A line along any stretch of the gap, which runs all the way round a screen.

use bytemuck::{Pod, Zeroable};
use spatil_config::Corner;

const TAU: f32 = std::f32::consts::TAU;
/// The path's corner radius, in gaps: any rounder and the line would cross a square window's corner.
const RADIUS: f32 = 1.1;

/// The path down the middle of the gap, clockwise from the end of the top left corner.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Round {
    rect: [f32; 4],
    radius: f32,
    /// From the edge of what it runs round.
    inset: f32,
}

impl Round {
    pub fn new(zone: [f32; 4], gap: f32) -> Self {
        let [x, y, w, h] = zone;
        let (w, h) = ((w - gap).max(1.0), (h - gap).max(1.0));
        Self { rect: [x + gap * 0.5, y + gap * 0.5, w, h], radius: (gap * RADIUS).min(w * 0.5).min(h * 0.5), inset: gap * 0.5 }
    }

    fn sides(&self) -> (f32, f32, f32) {
        (self.rect[2] - 2.0 * self.radius, self.rect[3] - 2.0 * self.radius, TAU / 4.0 * self.radius)
    }

    pub fn length(&self) -> f32 {
        let (w, h, bend) = self.sides();
        2.0 * (w + h) + 4.0 * bend
    }

    /// How far along the middle of a corner is.
    pub fn corner(&self, corner: Corner) -> f32 {
        let (w, h, bend) = self.sides();
        match corner {
            Corner::TopRight => w + bend * 0.5,
            Corner::BottomRight => w + h + bend * 1.5,
            Corner::BottomLeft => 2.0 * w + h + bend * 2.5,
            Corner::TopLeft => 2.0 * (w + h) + bend * 3.5,
        }
    }

    /// How far along from the middle of a corner the path is `away` from the screen's edge there.
    pub fn from_corner(&self, away: f32) -> f32 {
        let bend_ends = self.inset + self.radius;
        self.sides().2 * 0.5 + (away - bend_ends).max(0.0)
    }

    /// The point this far along, going round again past the end.
    pub fn at(&self, along: f32) -> [f32; 2] {
        let (w, h, bend) = self.sides();
        let [x, y, full_w, full_h] = self.rect;
        let r = self.radius;
        let (left, top, right, bottom) = (x + r, y + r, x + full_w - r, y + full_h - r);
        let mut s = along.rem_euclid(self.length());
        // Each side, then the bend after it: where it starts, which way it runs, the bend's centre.
        let legs = [
            (w, [left, y], [1.0, 0.0], [right, top]),
            (h, [x + full_w, top], [0.0, 1.0], [right, bottom]),
            (w, [right, y + full_h], [-1.0, 0.0], [left, bottom]),
            (h, [x, bottom], [0.0, -1.0], [left, top]),
        ];
        for (side, from, way, centre) in legs {
            if s <= side {
                return [from[0] + way[0] * s, from[1] + way[1] * s];
            }
            s -= side;
            if s <= bend {
                let (sin, cos) = (s / r).sin_cos();
                return [centre[0] + r * (way[0] * sin + way[1] * cos), centre[1] + r * (way[1] * sin - way[0] * cos)];
            }
            s -= bend;
        }
        [left, y]
    }
}

/// One stretch of the line, in HUD units.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GapLine {
    pub round: Round,
    pub from: f32,
    pub len: f32,
    pub width: f32,
    pub color: [f32; 4],
}

impl GapLine {
    /// The stretch `len` long whose middle is at `middle`.
    pub fn about(round: Round, middle: f32, len: f32, width: f32, color: [f32; 4]) -> Self {
        Self { round, from: middle - len * 0.5, len, width, color }
    }

    /// `k` is the HUD scale.
    pub fn uniform(&self, screen: [f32; 2], k: f32) -> GapLineUniform {
        let length = self.round.length();
        let len = self.len.clamp(0.0, length);
        let (a, b) = (self.round.at(self.from), self.round.at(self.from + len));
        GapLineUniform {
            rect: self.round.rect.map(|v| v * k),
            ends: [a[0], a[1], b[0], b[1]].map(|v| v * k),
            color: self.color,
            stretch: [self.from.rem_euclid(length) * k, len * k, length * k, self.width * 0.5 * k],
            screen: [screen[0], screen[1], self.round.radius * k, 0.0],
        }
    }
}

#[repr(C)]
#[derive(Copy, Clone, Pod, Zeroable)]
pub struct GapLineUniform {
    rect: [f32; 4],
    ends: [f32; 4],
    color: [f32; 4],
    stretch: [f32; 4],
    screen: [f32; 4],
}

/// How many lines can be in the gap at once.
pub const LINES: usize = 3;

pub struct GapLinePipeline {
    pipeline: wgpu::RenderPipeline,
    lines: [(wgpu::Buffer, wgpu::BindGroup); LINES],
}

impl GapLinePipeline {
    pub fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Self {
        let shader = device.create_shader_module(wgpu::include_wgsl!("shaders/gap_line.wgsl"));
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("gap line bind group layout"),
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
            label: Some("gap line pipeline layout"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("gap line pipeline"),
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
                    format,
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
        let lines = std::array::from_fn(|_| {
            let uniform = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("gap line uniform buffer"),
                size: std::mem::size_of::<GapLineUniform>() as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("gap line bind group"),
                layout: &layout,
                entries: &[wgpu::BindGroupEntry { binding: 0, resource: uniform.as_entire_binding() }],
            });
            (uniform, bind_group)
        });
        Self { pipeline, lines }
    }

    pub fn prepare(&self, queue: &wgpu::Queue, lines: &[Option<GapLine>; LINES], screen: [f32; 2], k: f32) {
        for (line, (uniform, _)) in lines.iter().zip(&self.lines) {
            if let Some(line) = line {
                queue.write_buffer(uniform, 0, bytemuck::bytes_of(&line.uniform(screen, k)));
            }
        }
    }

    /// The later ones over the earlier.
    pub fn draw(&self, pass: &mut wgpu::RenderPass<'_>, lines: &[Option<GapLine>; LINES]) {
        pass.set_pipeline(&self.pipeline);
        for (_, (_, bind_group)) in lines.iter().zip(&self.lines).filter(|(line, _)| line.is_some()) {
            pass.set_bind_group(0, bind_group, &[]);
            pass.draw(0..24, 0..1);
        }
    }
}

#[cfg(test)]
#[path = "tests/gap_line.rs"]
mod tests;
