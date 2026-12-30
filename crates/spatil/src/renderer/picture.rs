//! Pictures of what Spatil shows: a screen's frame before it is shown, and a window flat.

use smithay::backend::allocator::dmabuf::Dmabuf;
use smithay::backend::allocator::{Buffer as _, Fourcc, Modifier};
use smithay::reexports::wayland_server::backend::ObjectId;
use spatil_hud::render::gpu::begin_pass_over;
use spatil_hud::render::quad::{self, QuadUniform, Vertex, hud_mvp};

use super::cursor::{CursorDraw, CursorSource};
use super::{RenderTarget, WgpuState};

/// One surface of a flat picture: its rect in the picture's pixels.
#[derive(Debug, Clone, PartialEq)]
pub struct FlatPart {
    pub id: ObjectId,
    pub rect: [f32; 4],
}

/// The cursor in a flat picture.
#[derive(Debug, Clone, PartialEq)]
pub struct FlatCursor {
    pub source: CursorSource,
    pub rect: [f32; 4],
}

/// Draws textured quads with nothing behind them, premultiplied, on a target with no depth.
pub struct FlatPipeline(wgpu::RenderPipeline);

impl FlatPipeline {
    pub fn new(device: &wgpu::Device, format: wgpu::TextureFormat, quads: &quad::QuadPass) -> Self {
        let shader = quad::shader(device);
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("flat picture pipeline layout"),
            bind_group_layouts: &[Some(&quads.bind_group_layout)],
            immediate_size: 0,
        });
        Self(device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("flat picture pipeline"),
            layout: Some(&layout),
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
                    format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        }))
    }
}

/// Clears `view`, and leaves the pass open for more.
fn flat_pass<'e>(encoder: &'e mut wgpu::CommandEncoder, view: &wgpu::TextureView, clear: wgpu::Color) -> wgpu::RenderPass<'e> {
    encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("flat picture pass"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations { load: wgpu::LoadOp::Clear(clear), store: wgpu::StoreOp::Store },
        })],
        depth_stencil_attachment: None,
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    })
}

impl WgpuState {
    /// Draws `parts`, back to front, into `view` of `size`, which is empty where none of them is.
    pub fn draw_flat(&self, parts: &[FlatPart], cursor: Option<&FlatCursor>, view: &wgpu::TextureView, size: (u32, u32)) {
        let (w, h) = (size.0.max(1) as f32, size.1.max(1) as f32);
        let surfaces = parts.iter().filter_map(|part| {
            let (_, surface) = self.quads.iter().find(|(id, _)| *id == part.id)?;
            Some((&surface.quad, part.rect))
        });
        let cursor = cursor.and_then(|cursor| Some((self.cursor_texture(&cursor.source)?, cursor.rect)));
        let drawn: Vec<_> = surfaces.chain(cursor).collect();
        for (quad, rect) in &drawn {
            let uniform = QuadUniform::flat(hud_mvp(*rect, w, h), quad, 1.0);
            self.queue.write_buffer(&quad.uniform_buffer, 0, bytemuck::cast_slice(&[uniform]));
        }
        let mut encoder = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("flat picture") });
        {
            let mut pass = flat_pass(&mut encoder, view, wgpu::Color::TRANSPARENT);
            pass.set_pipeline(&self.flat_pipeline.0);
            self.hud.quads.bind(&mut pass);
            for (quad, _) in &drawn {
                self.hud.quads.draw(&mut pass, 0, &quad.bind_group);
            }
        }
        // By itself: the surfaces' uniforms are the world's again in the next frame.
        self.queue.submit([encoder.finish()]);
    }

    pub fn draw_black(&self, view: &wgpu::TextureView) {
        let mut encoder = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("black picture") });
        drop(flat_pass(&mut encoder, view, wgpu::Color::BLACK));
        self.queue.submit([encoder.finish()]);
    }

    /// Draws the cursor and night light over a frame drawn without them.
    pub fn paint_over(&mut self, target: &RenderTarget, cursor: Option<CursorDraw>, night_light: bool) -> (bool, bool) {
        let shown = std::mem::replace(&mut self.cursor_draw, cursor);
        let cursor = target.cursor && self.prepare_cursor(target);
        let night_light = night_light && self.prepare_night_light();
        if cursor || night_light {
            let mut encoder = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("paint over") });
            {
                let mut pass = begin_pass_over(&mut encoder, "paint over pass", target.view, target.depth);
                if cursor {
                    self.draw_cursor(&mut pass, target.size);
                }
                self.draw_night_light(&mut pass, night_light, target.size);
            }
            self.queue.submit([encoder.finish()]);
        }
        self.cursor_draw = shown;
        (cursor, night_light)
    }

    /// An app's own buffer, to draw into.
    pub fn import_drawable(&self, dmabuf: &Dmabuf) -> Result<wgpu::Texture, String> {
        let format = dmabuf.format();
        if !self.draw_modifiers.contains(&format.modifier) || !matches!(format.code, Fourcc::Argb8888 | Fourcc::Xrgb8888) {
            return Err(format!("cannot draw into {} with {:?}", format.code, format.modifier));
        }
        let (Some(fd), Some(stride), Some(offset)) = (dmabuf.handles().next(), dmabuf.strides().next(), dmabuf.offsets().next()) else {
            return Err("dmabuf has no plane".into());
        };
        let fd = fd.try_clone_to_owned().map_err(|e| format!("dup dmabuf fd: {e}"))?;
        super::dmabuf::import_target(&self.device, fd, (dmabuf.width(), dmabuf.height()), format.modifier, stride, offset)
    }
}

/// The modifiers an app's buffer may have for us to draw into it: the driver draws into them, and
/// takes them from an app at all.
pub(super) fn draw_modifiers(adapter: &wgpu::Adapter, format: wgpu::TextureFormat, imported: &[Modifier]) -> Vec<Modifier> {
    let imports = adapter.features().contains(wgpu::Features::VULKAN_EXTERNAL_MEMORY_DMA_BUF);
    if !imports || format != wgpu::TextureFormat::Bgra8UnormSrgb {
        return Vec::new();
    }
    super::query_render_modifiers(adapter).into_iter().filter(|m| imported.contains(m)).collect()
}
