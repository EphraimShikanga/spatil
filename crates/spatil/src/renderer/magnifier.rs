//! The magnifier: a finished frame, a part of it enlarged onto the screen, and its words over that.

use bytemuck::{Pod, Zeroable};
use smithay::utils::Transform;
use spatil_services::tray::TrayPixmap;
use wgpu::util::DeviceExt;

use super::rotate::sample_matrix;

#[repr(C)]
#[derive(Copy, Clone, Pod, Zeroable)]
struct MagnifierUniform {
    m: [f32; 4],
    o: [f32; 4],
    part: [f32; 4],
    words: [f32; 4],
    light: [f32; 4],
}

/// Words that are drawn at their own size, whatever the picture's.
pub struct Words {
    view: wgpu::TextureView,
    pub size: (u32, u32),
}

/// How a screen shows its frame: both rects are in parts of the upright screen.
pub struct Shown<'a> {
    pub part: [f32; 4],
    pub words: Option<(&'a Words, [f32; 4])>,
    pub light: [f32; 3],
}

/// A frame as large as its screen, drawn upright before it is enlarged.
pub struct Glass {
    pub view: wgpu::TextureView,
    pub size: (u32, u32),
}

pub struct MagnifierPipeline {
    pipeline: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    format: wgpu::TextureFormat,
    /// Stands in for the words when there are none.
    blank: wgpu::TextureView,
}

impl MagnifierPipeline {
    pub fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Self {
        let shader = device.create_shader_module(wgpu::include_wgsl!("../shaders/magnifier.wgsl"));
        let entry = |binding, ty| wgpu::BindGroupLayoutEntry { binding, visibility: wgpu::ShaderStages::FRAGMENT, ty, count: None };
        let texture = wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: true },
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        };
        let uniform = wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("magnifier bind group layout"),
            entries: &[
                entry(0, texture),
                entry(1, texture),
                entry(2, wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering)),
                entry(3, uniform),
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("magnifier pipeline layout"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("magnifier pipeline"),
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
                targets: &[Some(wgpu::ColorTargetState { format, blend: None, write_mask: wgpu::ColorWrites::ALL })],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("magnifier sampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let blank = texture_of(device, format, (1, 1), wgpu::TextureUsages::TEXTURE_BINDING);
        Self { pipeline, layout, sampler, format, blank: blank.create_view(&Default::default()) }
    }

    pub fn glass(&self, device: &wgpu::Device, size: (u32, u32)) -> Glass {
        let size = (size.0.max(1), size.1.max(1));
        let usage = wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING;
        Glass { view: texture_of(device, self.format, size, usage).create_view(&Default::default()), size }
    }

    pub fn words(&self, device: &wgpu::Device, queue: &wgpu::Queue, picture: &TrayPixmap) -> Words {
        let size = (picture.width, picture.height);
        let descriptor = texture_descriptor(wgpu::TextureFormat::Bgra8UnormSrgb, size, wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST);
        let texture = device.create_texture_with_data(queue, &descriptor, wgpu::util::TextureDataOrder::LayerMajor, &picture.bgra);
        Words { view: texture.create_view(&Default::default()), size }
    }

    /// Fills `target` with the part of `glass` that `shown` says, turned by `transform`, and submits it.
    pub fn draw(&self, device: &wgpu::Device, queue: &wgpu::Queue, glass: &Glass, transform: Transform, shown: &Shown, target: &wgpu::TextureView) {
        let [m00, m01, m10, m11, ox, oy] = sample_matrix(transform);
        let [r, g, b] = shown.light;
        let uniform = MagnifierUniform {
            m: [m00, m01, m10, m11],
            o: [ox, oy, 0.0, 0.0],
            part: shown.part,
            words: shown.words.map_or([0.0; 4], |(_, rect)| rect),
            light: [r, g, b, 1.0],
        };
        let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("magnifier uniform"),
            contents: bytemuck::bytes_of(&uniform),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let words = shown.words.map_or(&self.blank, |(words, _)| &words.view);
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("magnifier bind group"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&glass.view) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(words) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(&self.sampler) },
                wgpu::BindGroupEntry { binding: 3, resource: buffer.as_entire_binding() },
            ],
        });
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("magnifier") });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("magnifier pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: target,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &bind_group, &[]);
            pass.draw(0..3, 0..1);
        }
        queue.submit([encoder.finish()]);
    }
}

fn texture_descriptor(format: wgpu::TextureFormat, (width, height): (u32, u32), usage: wgpu::TextureUsages) -> wgpu::TextureDescriptor<'static> {
    wgpu::TextureDescriptor {
        label: Some("magnifier texture"),
        size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage,
        view_formats: &[],
    }
}

fn texture_of(device: &wgpu::Device, format: wgpu::TextureFormat, size: (u32, u32), usage: wgpu::TextureUsages) -> wgpu::Texture {
    device.create_texture(&texture_descriptor(format, size, usage))
}

#[cfg(test)]
#[path = "../tests/renderer/magnifier.rs"]
mod tests;
