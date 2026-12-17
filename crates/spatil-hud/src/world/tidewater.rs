//! Tidewater's pass: the sky and the water, one full-screen triangle behind everything.

use bytemuck::{Pod, Zeroable};

use super::sky::Sky;

#[repr(C)]
#[derive(Copy, Clone, Pod, Zeroable)]
pub struct TidewaterUniform {
    pub inv_view_proj: [[f32; 4]; 4],
    pub eye: [f32; 4],
    pub zenith: [f32; 4],
    pub horizon: [f32; 4],
    pub light: [f32; 4],
    pub sun: [f32; 4],
    pub params: [f32; 4],
}

/// What a frame of Tidewater needs besides the camera.
#[derive(Debug, Clone, Copy)]
pub struct TidewaterFrame {
    pub sky: Sky,
    /// The water's clock, s.
    pub time: f32,
    pub opacity: f32,
    /// Design units per world unit: how large the swell and the fog are against the windows.
    pub unit: f32,
    /// The water's height above the floor, world units.
    pub water: f32,
}

impl TidewaterUniform {
    pub fn new(inv_view_proj: [[f32; 4]; 4], eye: [f32; 3], frame: &TidewaterFrame) -> Self {
        let s = &frame.sky;
        let with = |v: [f32; 3], w: f32| [v[0], v[1], v[2], w];
        Self {
            inv_view_proj,
            eye: with(eye, frame.time),
            zenith: with(s.zenith, if s.moon { 1.0 } else { 0.0 }),
            horizon: with(s.horizon, 0.0),
            light: with(s.light, s.disc),
            sun: with(s.sun, s.glow),
            params: [s.night, frame.opacity, frame.unit, frame.water],
        }
    }
}

pub struct TidewaterPipeline {
    pub pipeline: wgpu::RenderPipeline,
    pub uniform_buffer: wgpu::Buffer,
    pub bind_group: wgpu::BindGroup,
}

impl TidewaterPipeline {
    pub fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Self {
        let shader = device.create_shader_module(wgpu::include_wgsl!("../shaders/tidewater.wgsl"));
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("tidewater bind group layout"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
                count: None,
            }],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("tidewater pipeline layout"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("tidewater pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState { module: &shader, entry_point: Some("vs_main"), buffers: &[], compilation_options: Default::default() },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    // Alpha-blended over the grid, so the world fades in and out.
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState::default(),
            // Behind everything: it never tests or writes depth.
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
            label: Some("tidewater uniform"),
            size: std::mem::size_of::<TidewaterUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("tidewater bind group"),
            layout: &layout,
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: uniform_buffer.as_entire_binding() }],
        });
        Self { pipeline, uniform_buffer, bind_group }
    }
}
