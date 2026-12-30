//! A rotated or mirrored output: its frame drawn upright offscreen, then turned onto the screen.

use bytemuck::{Pod, Zeroable};
use smithay::utils::Transform;

#[repr(C)]
#[derive(Copy, Clone, Pod, Zeroable)]
struct RotateUniform {
    m: [f32; 4],
    o: [f32; 4],
}

/// For a scanout pixel's uv, the uv of the upright frame it shows: `[m00, m01, m10, m11, ox, oy]`.
/// `_90` is a monitor turned a quarter clockwise: the frame's top runs down its left edge.
pub fn sample_matrix(transform: Transform) -> [f32; 6] {
    match transform {
        Transform::Normal => [1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
        Transform::_90 => [0.0, -1.0, 1.0, 0.0, 1.0, 0.0],
        Transform::_180 => [-1.0, 0.0, 0.0, -1.0, 1.0, 1.0],
        Transform::_270 => [0.0, 1.0, -1.0, 0.0, 0.0, 1.0],
        Transform::Flipped => [-1.0, 0.0, 0.0, 1.0, 1.0, 0.0],
        Transform::Flipped90 => [0.0, 1.0, 1.0, 0.0, 0.0, 0.0],
        Transform::Flipped180 => [1.0, 0.0, 0.0, -1.0, 0.0, 1.0],
        Transform::Flipped270 => [0.0, -1.0, -1.0, 0.0, 1.0, 1.0],
    }
}

/// The scanout size for an upright frame of `size`, and back: a quarter turn swaps the sides.
pub fn turned(size: (u32, u32), transform: Transform) -> (u32, u32) {
    match transform {
        Transform::_90 | Transform::_270 | Transform::Flipped90 | Transform::Flipped270 => (size.1, size.0),
        _ => size,
    }
}

pub struct RotatePipeline {
    pipeline: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    smooth: wgpu::Sampler,
}

/// One output's upright frame and how it turns onto the screen.
pub struct Rotated {
    pub view: wgpu::TextureView,
    pub size: (u32, u32),
    pub transform: Transform,
    bind_group: wgpu::BindGroup,
}

impl RotatePipeline {
    pub fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Self {
        let shader = device.create_shader_module(wgpu::include_wgsl!("../shaders/rotate.wgsl"));
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("rotate bind group layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("rotate pipeline layout"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("rotate pipeline"),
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
        // Pixel for pixel: nearest keeps text as sharp as an upright screen's.
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("rotate sampler"),
            mag_filter: wgpu::FilterMode::Nearest,
            min_filter: wgpu::FilterMode::Nearest,
            ..Default::default()
        });
        let smooth = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("shrink sampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        Self { pipeline, layout, sampler, smooth }
    }

    /// The offscreen frame for an output that shows `size` upright, turned by `transform`.
    pub fn target(&self, device: &wgpu::Device, format: wgpu::TextureFormat, size: (u32, u32), transform: Transform) -> Rotated {
        let (w, h) = (size.0.max(1), size.1.max(1));
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("rotated output frame"),
            size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let bind_group = self.bind_group(device, &view, &self.sampler, sample_matrix(transform), false);
        Rotated { view, size: (w, h), transform, bind_group }
    }

    fn bind_group(&self, device: &wgpu::Device, view: &wgpu::TextureView, sampler: &wgpu::Sampler, map: [f32; 6], opaque: bool) -> wgpu::BindGroup {
        let [m00, m01, m10, m11, ox, oy] = map;
        let uniform = RotateUniform { m: [m00, m01, m10, m11], o: [ox, oy, f32::from(opaque), 0.0] };
        let buffer = wgpu::util::DeviceExt::create_buffer_init(
            device,
            &wgpu::util::BufferInitDescriptor {
                label: Some("rotate uniform"),
                contents: bytemuck::cast_slice(&[uniform]),
                usage: wgpu::BufferUsages::UNIFORM,
            },
        );
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("rotate bind group"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(view) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(sampler) },
                wgpu::BindGroupEntry { binding: 2, resource: buffer.as_entire_binding() },
            ],
        })
    }

    /// Turns `rotated`'s frame onto `target` and submits it.
    pub fn draw(&self, device: &wgpu::Device, queue: &wgpu::Queue, rotated: &Rotated, target: &wgpu::TextureView) {
        self.fill(device, queue, &rotated.bind_group, target);
    }

    /// Fills `target` with the part of the frame in `from` that `map` finds, and submits it.
    pub fn copy(&self, device: &wgpu::Device, queue: &wgpu::Queue, from: &wgpu::TextureView, map: [f32; 6], target: &wgpu::TextureView) {
        self.fill(device, queue, &self.bind_group(device, from, &self.sampler, map, true), target);
    }

    /// Fills `target` with all of `from`, see-through where that is. At half its size every pixel is
    /// the mean of four; at less, some are left out.
    pub fn shrink(&self, device: &wgpu::Device, queue: &wgpu::Queue, from: &wgpu::TextureView, target: &wgpu::TextureView) {
        let whole = sample_matrix(Transform::Normal);
        self.fill(device, queue, &self.bind_group(device, from, &self.smooth, whole, false), target);
    }

    fn fill(&self, device: &wgpu::Device, queue: &wgpu::Queue, bind_group: &wgpu::BindGroup, target: &wgpu::TextureView) {
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("rotate") });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("rotate pass"),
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
            pass.set_bind_group(0, bind_group, &[]);
            pass.draw(0..3, 0..1);
        }
        queue.submit(std::iter::once(encoder.finish()));
    }
}

/// `sample_matrix` for one piece of the upright frame, `[x, y, w, h]` of its `size` pixels.
pub fn piece_matrix(transform: Transform, piece: [u32; 4], size: (u32, u32)) -> [f32; 6] {
    let [m00, m01, m10, m11, ox, oy] = sample_matrix(transform);
    let (w, h) = (size.0.max(1) as f32, size.1.max(1) as f32);
    let [x, y, pw, ph] = piece.map(|v| v as f32);
    let (sx, sy) = (pw / w, ph / h);
    [m00 * sx, m01 * sx, m10 * sy, m11 * sy, x / w + ox * sx, y / h + oy * sy]
}

#[cfg(test)]
#[path = "../tests/renderer/rotate.rs"]
mod tests;
