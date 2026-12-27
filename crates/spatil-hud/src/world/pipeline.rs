use cgmath::{Matrix4, Point3, Vector3};
use spatil_world::camera::OPENGL_TO_WGPU_MATRIX;

use crate::render::quad::{self, QuadPass, Vertex};

/// Windows in the world, on the HUD's unit quad.
pub struct QuadPipeline {
    pub pipeline: wgpu::RenderPipeline,
    /// For raised windows: drawn back to front over the finished world, which never hides them.
    pub over: wgpu::RenderPipeline,
    /// For windows you can see through: drawn after the floor, which must show behind them.
    pub fading: wgpu::RenderPipeline,
}

impl QuadPipeline {
    pub fn new(device: &wgpu::Device, surface_format: wgpu::TextureFormat, quads: &QuadPass) -> Self {
        let shader = quad::shader(device);

        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("quad pipeline layout"),
            bind_group_layouts: &[Some(&quads.bind_group_layout)],
            immediate_size: 0,
        });

        let build = |label: &str, depth_compare: wgpu::CompareFunction, depth_write: bool| device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some(label),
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
                depth_write_enabled: Some(depth_write),
                depth_compare: Some(depth_compare),
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });
        let pipeline = build("quad pipeline", wgpu::CompareFunction::Less, true);
        let over = build("raised quad pipeline", wgpu::CompareFunction::Always, true);
        let fading = build("fading quad pipeline", wgpu::CompareFunction::Less, false);

        Self { pipeline, over, fading }
    }
}

/// The sun's orthographic view over a floor `radius` world units around the origin.
pub fn light_view_projection(light_position: [f32; 3], radius: f32) -> Matrix4<f32> {
    let eye = Point3::new(light_position[0], light_position[1], light_position[2]);
    let view = Matrix4::look_at_rh(eye, Point3::new(0.0, 0.0, 0.0), Vector3::unit_y());
    let proj = cgmath::ortho(-radius, radius, -radius, radius, 0.1, 30.0);
    OPENGL_TO_WGPU_MATRIX * proj * view
}
