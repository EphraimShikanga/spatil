//! Plain boxes and balls in the world, fogged like it.

use bytemuck::{Pod, Zeroable};

#[repr(C)]
#[derive(Copy, Clone, Pod, Zeroable)]
pub struct SolidUniform {
    pub view_proj: [[f32; 4]; 4],
    pub eye: [f32; 4],
    /// The colour of distance, and the fog's density.
    pub fog: [f32; 4],
}

/// A box, by its middle and its half-size vectors.
#[repr(C)]
#[derive(Copy, Clone, Debug, Pod, Zeroable)]
pub struct SolidInstance {
    pub centre: [f32; 3],
    pub axes: [[f32; 3]; 3],
    pub color: [f32; 4],
    /// How much of it the fog never hides, and 1 to draw the ball inside it.
    pub look: [f32; 2],
}

impl SolidInstance {
    const ATTRIBS: [wgpu::VertexAttribute; 6] = wgpu::vertex_attr_array![
        0 => Float32x3, 1 => Float32x3, 2 => Float32x3, 3 => Float32x3, 4 => Float32x4, 5 => Float32x2
    ];

    fn layout() -> wgpu::VertexBufferLayout<'static> {
        wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<Self>() as wgpu::BufferAddress,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &Self::ATTRIBS,
        }
    }
}

pub struct SolidPipeline {
    pipeline: wgpu::RenderPipeline,
    /// See-through boxes, drawn over the finished floor.
    glow: wgpu::RenderPipeline,
    uniform_buffer: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
    instances: wgpu::Buffer,
    room: usize,
    solid: u32,
    all: u32,
}

const VERTICES: u32 = 36;

impl SolidPipeline {
    pub fn new(device: &wgpu::Device, surface_format: wgpu::TextureFormat) -> Self {
        let shader = device.create_shader_module(wgpu::include_wgsl!("../shaders/solid.wgsl"));
        let bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("solid bind group layout"),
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
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("solid pipeline layout"),
            bind_group_layouts: &[Some(&bind_group_layout)],
            immediate_size: 0,
        });
        let build = |label: &str, depth_write: bool| {
            let targets = [Some(wgpu::ColorTargetState {
                format: surface_format,
                blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                write_mask: wgpu::ColorWrites::ALL,
            })];
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vs_main"),
                    buffers: &[Some(SolidInstance::layout())],
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some("fs_main"),
                    targets: &targets,
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                }),
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: wgpu::TextureFormat::Depth32Float,
                    depth_write_enabled: Some(depth_write),
                    depth_compare: Some(wgpu::CompareFunction::Less),
                    stencil: wgpu::StencilState::default(),
                    bias: wgpu::DepthBiasState::default(),
                }),
                multisample: wgpu::MultisampleState::default(),
                multiview_mask: None,
                cache: None,
            })
        };
        let uniform_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("solid uniform buffer"),
            size: std::mem::size_of::<SolidUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("solid bind group"),
            layout: &bind_group_layout,
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: uniform_buffer.as_entire_binding() }],
        });
        let room = 64;
        Self {
            pipeline: build("solid pipeline", true),
            glow: build("solid glow pipeline", false),
            uniform_buffer,
            bind_group,
            instances: instance_buffer(device, room),
            room,
            solid: 0,
            all: 0,
        }
    }

    /// What there is to draw from now on: `solid` boxes, and `glowing` ones you can see through.
    pub fn set(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, solid: &[SolidInstance], glowing: &[SolidInstance]) {
        let all: Vec<SolidInstance> = solid.iter().chain(glowing).copied().collect();
        if all.len() > self.room {
            self.room = all.len().next_power_of_two();
            self.instances = instance_buffer(device, self.room);
        }
        if !all.is_empty() {
            queue.write_buffer(&self.instances, 0, bytemuck::cast_slice(&all));
        }
        (self.solid, self.all) = (solid.len() as u32, all.len() as u32);
    }

    pub fn prepare(&self, queue: &wgpu::Queue, uniform: SolidUniform) {
        queue.write_buffer(&self.uniform_buffer, 0, bytemuck::cast_slice(&[uniform]));
    }

    pub fn draw(&self, pass: &mut wgpu::RenderPass<'_>) {
        self.draw_range(pass, &self.pipeline, 0..self.solid);
    }

    pub fn draw_glowing(&self, pass: &mut wgpu::RenderPass<'_>) {
        self.draw_range(pass, &self.glow, self.solid..self.all);
    }

    fn draw_range(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        pipeline: &wgpu::RenderPipeline,
        range: std::ops::Range<u32>,
    ) {
        if range.is_empty() {
            return;
        }
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, &self.bind_group, &[]);
        pass.set_vertex_buffer(0, self.instances.slice(..));
        pass.draw(0..VERTICES, range);
    }
}

fn instance_buffer(device: &wgpu::Device, room: usize) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("solid instance buffer"),
        size: (room * std::mem::size_of::<SolidInstance>()) as u64,
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}
