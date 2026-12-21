use bytemuck::{Pod, Zeroable};
use cgmath::Matrix4;
use wgpu::util::DeviceExt;

use super::texture::TexturedQuad;

#[repr(C)]
#[derive(Copy, Clone, Pod, Zeroable)]
pub struct QuadUniform {
    pub mvp: [[f32; 4]; 4],
    pub model: [[f32; 4]; 4],
    pub uv_scale: [f32; 2],
    pub alpha: f32,
    pub border_width: f32,
    pub tint: [f32; 4],
    pub border_color: [f32; 4],
    pub surface_alpha: f32,
    /// 0..1: the faint light rim of a window a dragged one lines up with.
    pub rim: f32,
    pub uv_offset: [f32; 2],
}

impl QuadUniform {
    /// A quad drawn straight to the screen: no border, tint or model of its own.
    pub fn flat(mvp: Matrix4<f32>, quad: &TexturedQuad, alpha: f32) -> Self {
        let (uv_offset, uv_scale) = quad.uv();
        Self {
            mvp: mvp.into(),
            model: mvp.into(),
            uv_scale,
            alpha,
            border_width: 0.0,
            tint: [0.0; 4],
            border_color: [0.0; 4],
            surface_alpha: if quad.has_alpha { 1.0 } else { 0.0 },
            rim: 0.0,
            uv_offset,
        }
    }
}

#[repr(C)]
#[derive(Copy, Clone, Pod, Zeroable)]
pub struct Vertex {
    pub position: [f32; 3],
    pub uv: [f32; 2],
}

impl Vertex {
    const ATTRIBS: [wgpu::VertexAttribute; 2] =
        wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x2];

    pub fn layout() -> wgpu::VertexBufferLayout<'static> {
        wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<Vertex>() as wgpu::BufferAddress,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &Self::ATTRIBS,
        }
    }
}

// Unit quad in the XY plane, centered at the origin, spanning [-0.5, 0.5].
const QUAD_VERTICES: &[Vertex] = &[
    Vertex {
        position: [-0.5, -0.5, 0.0],
        uv: [0.0, 1.0],
    },
    Vertex {
        position: [0.5, -0.5, 0.0],
        uv: [1.0, 1.0],
    },
    Vertex {
        position: [0.5, 0.5, 0.0],
        uv: [1.0, 0.0],
    },
    Vertex {
        position: [-0.5, 0.5, 0.0],
        uv: [0.0, 0.0],
    },
];
const QUAD_INDICES: &[u16] = &[0, 1, 2, 0, 2, 3];

pub struct TrayQuad {
    pub key: String,
    pub rect: [f32; 4],
    pub alpha: f32,
    /// Top-left, top-right, bottom-right, bottom-left on screen (logical px) when the texture
    /// lies in a CSS 3D plane rather than in `rect`.
    pub corners: Option<[[f32; 2]; 4]>,
}

/// The homography taking the unit square (u right, v down) to four screen corners.
pub fn square_to_quad(c: [[f32; 2]; 4]) -> [[f32; 3]; 3] {
    let [[x0, y0], [x1, y1], [x2, y2], [x3, y3]] = c;
    let (dx1, dy1) = (x1 - x2, y1 - y2);
    let (dx2, dy2) = (x3 - x2, y3 - y2);
    let (sx, sy) = (x0 - x1 + x2 - x3, y0 - y1 + y2 - y3);
    let det = dx1 * dy2 - dx2 * dy1;
    let (g, h) = if det.abs() < 1e-12 { (0.0, 0.0) } else { ((sx * dy2 - dx2 * sy) / det, (dx1 * sy - sx * dy1) / det) };
    [
        [x1 - x0 + g * x1, x3 - x0 + h * x3, x0],
        [y1 - y0 + g * y1, y3 - y0 + h * y3, y0],
        [g, h, 1.0],
    ]
}

/// A clip-space matrix for the unit HUD quad (±0.5, y up) drawn into four screen corners,
/// with `w` so the texture is sampled perspective-correctly.
#[rustfmt::skip]
pub fn projected_mvp(corners: [[f32; 2]; 4], screen_w: f32, screen_h: f32) -> Matrix4<f32> {
    let h = square_to_quad(corners);
    // (px, py) -> (u, v) = (px + 0.5, 0.5 - py); then screen (X, Y, W) = H·(u, v, 1);
    // clip = (2X/sw - W, W - 2Y/sh, 0, W).
    let row = |r: [f32; 3]| [r[0], -r[1], 0.5 * r[0] + 0.5 * r[1] + r[2]];
    let (x, y, w) = (row(h[0]), row(h[1]), row(h[2]));
    let cx = [2.0 * x[0] / screen_w - w[0], 2.0 * x[1] / screen_w - w[1], 2.0 * x[2] / screen_w - w[2]];
    let cy = [w[0] - 2.0 * y[0] / screen_h, w[1] - 2.0 * y[1] / screen_h, w[2] - 2.0 * y[2] / screen_h];
    // Column-major: columns multiply px, py, pz, 1.
    Matrix4::new(
        cx[0], cy[0], 0.0, w[0],
        cx[1], cy[1], 0.0, w[1],
        0.0,   0.0,   0.0, 0.0,
        cx[2], cy[2], 0.0, w[2],
    )
}

#[rustfmt::skip]
pub fn hud_mvp(rect: [f32; 4], screen_w: f32, screen_h: f32) -> Matrix4<f32> {
    let [x, y, w, h] = rect;
    let (cx, cy) = (x + w * 0.5, y + h * 0.5);
    Matrix4::new(
        2.0 * w / screen_w,          0.0,                         0.0, 0.0,
        0.0,                         2.0 * h / screen_h,          0.0, 0.0,
        0.0,                         0.0,                         0.0, 0.0,
        2.0 * cx / screen_w - 1.0,   1.0 - 2.0 * cy / screen_h,   0.0, 1.0,
    )
}

pub fn shader(device: &wgpu::Device) -> wgpu::ShaderModule {
    device.create_shader_module(wgpu::include_wgsl!("../shaders/quad.wgsl"))
}

/// The unit quad every texture is drawn on, and the pipeline that puts it flat on the screen.
pub struct QuadPass {
    pub pipeline: wgpu::RenderPipeline,
    pub bind_group_layout: wgpu::BindGroupLayout,
    vertex_buffer: wgpu::Buffer,
    index_buffer: wgpu::Buffer,
}

impl QuadPass {
    pub fn new(device: &wgpu::Device, surface_format: wgpu::TextureFormat) -> Self {
        let shader = shader(device);

        let bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("quad bind group layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    // vs reads mvp/uv_scale; fs reads alpha/tint (glass material).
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
            label: Some("hud pipeline layout"),
            bind_group_layouts: &[Some(&bind_group_layout)],
            immediate_size: 0,
        });

        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("hud pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                buffers: &[Some(Vertex::layout())],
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

        let vertex_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("quad vertex buffer"),
            contents: bytemuck::cast_slice(QUAD_VERTICES),
            usage: wgpu::BufferUsages::VERTEX,
        });
        let index_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("quad index buffer"),
            contents: bytemuck::cast_slice(QUAD_INDICES),
            usage: wgpu::BufferUsages::INDEX,
        });

        Self { pipeline, bind_group_layout, vertex_buffer, index_buffer }
    }

    pub fn bind(&self, pass: &mut wgpu::RenderPass<'_>) {
        pass.set_vertex_buffer(0, self.vertex_buffer.slice(..));
        pass.set_index_buffer(self.index_buffer.slice(..), wgpu::IndexFormat::Uint16);
    }

    pub fn draw(&self, pass: &mut wgpu::RenderPass<'_>, group: u32, bind_group: &wgpu::BindGroup) {
        pass.set_bind_group(group, bind_group, &[]);
        pass.draw_indexed(0..QUAD_INDICES.len() as u32, 0, 0..1);
    }

    #[allow(clippy::too_many_arguments)]
    pub fn texture(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        width: u32,
        height: u32,
        stride: u32,
        bytes: &[u8],
        has_alpha: bool,
    ) -> TexturedQuad {
        TexturedQuad::from_bytes(device, queue, &self.bind_group_layout, width, height, stride, bytes, has_alpha)
    }
}

#[cfg(test)]
#[path = "../tests/render/quad.rs"]
mod tests;
