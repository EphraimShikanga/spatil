//! Draws the scene with the compositor's own passes, then the orb and card from a HUD frame.

use cgmath::SquareMatrix;
use spatil_config::{Shell, Strata, parse_hex_color};
use spatil_hud::frame::HudFrame;
use spatil_hud::orb::OrbPipeline;
use spatil_hud::render::HudRenderer;
use spatil_hud::render::gpu;
use spatil_hud::render::quad::{QuadPass, QuadUniform, hud_mvp};
use spatil_hud::render::texture::TexturedQuad;
use spatil_hud::world::grid::{GridPipeline, GridUniform};
use spatil_hud::world::pipeline::{QuadPipeline, light_view_projection};
use spatil_hud::world::shadow::{LightUniform, ShadowMap, ShadowPipeline};

use crate::scene::{Pane, Scene, Status, WORLD_SCALE};

const HUD_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;
/// Outline panes, in world units (about 1.5 px at their depth in the default framing).
const OUTLINE_WIDTH: f32 = 0.006;

struct PaneGpu {
    quad: TexturedQuad,
    shadow_bind_group: wgpu::BindGroup,
}

/// The orb and card, drawn once into a texture of their own, and where they sit.
struct HudLayer {
    quad: TexturedQuad,
    /// Logical px.
    size: [f32; 2],
}

pub struct Renderer {
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    format: wgpu::TextureFormat,
    depth: wgpu::TextureView,
    size: (u32, u32),
    quads: QuadPass,
    world: QuadPipeline,
    shadow_map: ShadowMap,
    shadow: ShadowPipeline,
    grid: GridPipeline,
    panes: Vec<PaneGpu>,
    colors: [[f32; 4]; 4],
    hud: Option<HudLayer>,
}

impl Renderer {
    pub fn new(device: wgpu::Device, queue: wgpu::Queue, format: wgpu::TextureFormat, size: (u32, u32), scene: &Scene) -> Self {
        let quads = QuadPass::new(&device, format);
        let world = QuadPipeline::new(&device, format, &quads);
        let shadow_map = ShadowMap::new(&device, scene.strata.shadow_map_size.min(2048));
        let shadow = ShadowPipeline::new(&device);
        let grid = GridPipeline::new(&device, format, &shadow_map);
        let panes = scene
            .panes
            .iter()
            .map(|pane| {
                let (w, h) = ((pane.size[0] * WORLD_SCALE) as u32, (pane.size[1] * WORLD_SCALE) as u32);
                let quad = TexturedQuad::from_rgba(&device, &queue, &quads.bind_group_layout, w, h, &pane_pixels(w, h, pane), false);
                let shadow_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("pane shadow bind group"),
                    layout: &shadow.quad_bind_group_layout,
                    entries: &[wgpu::BindGroupEntry { binding: 0, resource: quad.uniform_buffer.as_entire_binding() }],
                });
                PaneGpu { quad, shadow_bind_group }
            })
            .collect();
        let s: &Strata = &scene.strata;
        let colors = [s.grid_color.as_str(), s.void_color.as_str(), s.axis_color.as_str(), "#5F6672"].map(parse_hex_color);
        let depth = gpu::create_depth_view(&device, size.0, size.1);
        Self { device, queue, format, depth, size, quads, world, shadow_map, shadow, grid, panes, colors, hud: None }
    }

    /// Draws `frame`'s orb and card once; every later frame composites the result.
    pub fn set_hud(&mut self, frame: &HudFrame, shell: &Shell) {
        let [w, h] = frame.size;
        let mut hud = HudRenderer::new(&self.device, &self.queue, HUD_FORMAT, (w, h), frame.scale, shell);
        hud.rgba_icons = true;
        frame.apply(&mut hud);
        hud.shape();
        hud.upload();
        let orb = OrbPipeline::new(&self.device, &self.queue, HUD_FORMAT);
        if let Some(uniform) = &frame.orb {
            self.queue.write_buffer(&orb.uniform_buffer, 0, bytemuck::cast_slice(uniform));
        }
        let texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("hud layer"),
            size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: HUD_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let depth = gpu::create_depth_view(&self.device, w, h);
        let mut encoder = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("hud layer") });
        {
            // Cleared transparent: blending over it leaves premultiplied colour, which the
            // quad shader expects of a texture with alpha.
            let mut pass = gpu::begin_pass(&mut encoder, "hud layer", &view, &depth, [0.0; 4]);
            if frame.orb.is_some() {
                pass.set_pipeline(&orb.pipeline);
                pass.set_bind_group(0, &orb.uniform_bind_group, &[]);
                pass.draw(0..6, 0..1);
            }
            hud.draw(&mut pass);
        }
        self.queue.submit(std::iter::once(encoder.finish()));
        let quad = TexturedQuad::from_wgpu_texture(&self.device, &self.quads.bind_group_layout, texture, w, h, [1.0, 1.0], true);
        self.hud = Some(HudLayer { quad, size: [w as f32 / frame.scale, h as f32 / frame.scale] });
    }

    pub fn resize(&mut self, width: u32, height: u32) {
        if (width, height) != self.size && width > 0 && height > 0 {
            self.size = (width, height);
            self.depth = gpu::create_depth_view(&self.device, width, height);
        }
    }

    pub fn format(&self) -> wgpu::TextureFormat {
        self.format
    }

    /// One frame into `view`, `dpr` device pixels per CSS pixel.
    pub fn render(&mut self, scene: &Scene, view: &wgpu::TextureView, dpr: f32) {
        let (w, h) = (self.size.0 as f32, self.size.1 as f32);
        let camera = scene.camera(w / h);
        let view_proj = camera.build_view_projection_matrix();
        let inv_view_proj = view_proj.invert().unwrap_or_else(cgmath::Matrix4::identity);
        let radius = (w.max(h) / dpr) / WORLD_SCALE / 2.0 + 3.0;
        let light = light_view_projection(scene.strata.light_position, radius);
        let [grid_color, void_color, axis_color, outline] = self.colors;

        let mut order: Vec<usize> = (0..scene.panes.len()).collect();
        order.sort_by(|&a, &b| scene.panes[a].pos.z.total_cmp(&scene.panes[b].pos.z));
        for (pane, gpu) in scene.panes.iter().zip(&self.panes) {
            let model = scene.model(pane);
            let lit = pane.status == Status::Works;
            let (uv_offset, uv_scale) = gpu.quad.uv();
            self.queue.write_buffer(
                &gpu.quad.uniform_buffer,
                0,
                bytemuck::cast_slice(&[QuadUniform {
                    mvp: (view_proj * model).into(),
                    model: model.into(),
                    uv_scale,
                    // An outline pane's inside draws nothing, but still hides the floor.
                    alpha: if lit { 1.0 } else { 0.0 },
                    border_width: if lit { 0.0 } else { OUTLINE_WIDTH },
                    tint: [0.0; 4],
                    border_color: outline,
                    surface_alpha: 0.0,
                    _pad: 0.0,
                    uv_offset,
                }]),
            );
        }
        self.queue.write_buffer(&self.shadow.light_uniform_buffer, 0, bytemuck::cast_slice(&[LightUniform { view_proj: light.into() }]));
        self.queue.write_buffer(
            &self.grid.uniform_buffer,
            0,
            bytemuck::cast_slice(&[GridUniform {
                inv_view_proj: inv_view_proj.into(),
                light_view_proj: light.into(),
                camera_eye: [camera.eye.x, camera.eye.y, camera.eye.z, 1.0],
                grid_color,
                void_color,
                axis_color,
                grid_extent: scene.strata.grid_extent,
                grid_level: scene.strata.grid_level,
                grid_spacing: scene.strata.grid_spacing,
                fog_density: scene.strata.fog_density,
                enable_shadows: if scene.strata.enable_shadows { 1.0 } else { 0.0 },
                opacity: 1.0,
                _pad: [0.0; 2],
            }]),
        );
        if let Some(hud) = &self.hud {
            let k = dpr * (h / dpr / hud.size[1]).min(1.0);
            let (hw, hh) = (hud.size[0] * k, hud.size[1] * k);
            let mvp = hud_mvp([w - hw, h - hh, hw, hh], w, h);
            self.queue.write_buffer(&hud.quad.uniform_buffer, 0, bytemuck::cast_slice(&[QuadUniform::flat(mvp, &hud.quad, 1.0)]));
        }

        let mut encoder = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("frame") });
        if scene.strata.enable_shadows {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("shadow"),
                color_attachments: &[],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.shadow_map.view,
                    depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Store }),
                    stencil_ops: None,
                }),
                occlusion_query_set: None,
                timestamp_writes: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.shadow.pipeline);
            pass.set_bind_group(0, &self.shadow.light_bind_group, &[]);
            self.quads.bind(&mut pass);
            for (pane, gpu) in scene.panes.iter().zip(&self.panes) {
                if pane.status == Status::Works {
                    self.quads.draw(&mut pass, 1, &gpu.shadow_bind_group);
                }
            }
        }
        {
            let mut pass = gpu::begin_pass(&mut encoder, "world", view, &self.depth, void_color);
            pass.set_pipeline(&self.world.pipeline);
            self.quads.bind(&mut pass);
            for &i in &order {
                self.quads.draw(&mut pass, 0, &self.panes[i].quad.bind_group);
            }
            pass.set_pipeline(&self.grid.pipeline);
            pass.set_bind_group(0, &self.grid.uniform_bind_group, &[]);
            pass.set_bind_group(1, &self.grid.shadow_bind_group, &[]);
            pass.draw(0..3, 0..1);
            if let Some(hud) = &self.hud {
                pass.set_pipeline(&self.quads.pipeline);
                self.quads.bind(&mut pass);
                self.quads.draw(&mut pass, 0, &hud.quad.bind_group);
            }
        }
        self.queue.submit(std::iter::once(encoder.finish()));
    }
}

/// A lit pane's face as RGBA: the card colour, a title bar and a few lines of content.
/// An outline pane's face is never seen.
fn pane_pixels(w: u32, h: u32, pane: &Pane) -> Vec<u8> {
    let rgba = |hex: u32| [(hex >> 16) as u8, (hex >> 8 & 0xff) as u8, (hex & 0xff) as u8, 255u8];
    let (card, bar, line, edge) = (rgba(0x171B22), rgba(0x1D2128), rgba(0x2B3037), rgba(0x252A31));
    let lines: [(u32, u32); 5] = [(96, 420), (132, 520), (168, 360), (240, 470), (276, 300)];
    let mut out = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let px = if pane.status != Status::Works {
                card
            } else if x < 2 || y < 2 || x + 2 >= w || y + 2 >= h {
                edge
            } else if y < 56 {
                if (22..34).contains(&y) && x >= 32 && x < 32 + 11 * (pane.name.len() as u32).min(36) { line } else { bar }
            } else if lines.iter().any(|&(ly, lw)| y >= ly && y < ly + 14 && x >= 32 && x < 32 + lw.min(w - 64)) {
                line
            } else {
                card
            };
            out.extend_from_slice(&px);
        }
    }
    out
}
