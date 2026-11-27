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
    /// A thin ring filled clockwise from twelve to `level`, over a faint track.
    Ring = 4,
    /// A 2.5px stroke of radius `params[0]` about the rect's centre, from twelve clockwise
    /// to `level`, butt-capped: one layer of the level ring.
    Arc = 5,
    /// A band `level` px wide just inside the rounded rect: an inset focus ring.
    Outline = 6,
    /// A soft shadow of the rounded rect, blur `level` px.
    Drop = 7,
}

#[repr(C)]
#[derive(Copy, Clone, Pod, Zeroable)]
pub struct PanelInstance {
    pub rect: [f32; 4],
    pub params: [f32; 4],
    pub color: [f32; 4],
}

impl PanelInstance {
    const ATTRIBS: [wgpu::VertexAttribute; 3] =
        wgpu::vertex_attr_array![0 => Float32x4, 1 => Float32x4, 2 => Float32x4];

    fn layout() -> wgpu::VertexBufferLayout<'static> {
        wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<PanelInstance>() as wgpu::BufferAddress,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &Self::ATTRIBS,
        }
    }

    pub fn new(rect: [f32; 4], radius: f32, alpha: f32, kind: PanelKind) -> Self {
        Self {
            rect,
            params: [radius, alpha, kind as u8 as f32, 0.0],
            color: [0.0; 4],
        }
    }

    pub fn ring(rect: [f32; 4], level: f32, color: [f32; 4]) -> Self {
        Self {
            rect,
            params: [0.0, 1.0, PanelKind::Ring as u8 as f32, level],
            color,
        }
    }

    pub fn arc(rect: [f32; 4], radius: f32, level: f32, color: [f32; 4]) -> Self {
        Self { rect, params: [radius, 1.0, PanelKind::Arc as u8 as f32, level], color }
    }

    pub fn outline(rect: [f32; 4], radius: f32, width: f32, color: [f32; 4]) -> Self {
        Self { rect, params: [radius, 1.0, PanelKind::Outline as u8 as f32, width], color }
    }

    pub fn drop(rect: [f32; 4], radius: f32, blur: f32, color: [f32; 4]) -> Self {
        Self { rect, params: [radius, 1.0, PanelKind::Drop as u8 as f32, blur], color }
    }

    /// The same plate in HUD pixels.
    pub fn scaled(&self, k: f32) -> Self {
        let mut p = *self;
        p.rect = p.rect.map(|v| v * k);
        p.params[0] *= k;
        p
    }

    pub fn fill(rect: [f32; 4], radius: f32, color: [f32; 4]) -> Self {
        Self {
            rect,
            params: [radius, 1.0, PanelKind::Fill as u8 as f32, 0.0],
            color,
        }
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
