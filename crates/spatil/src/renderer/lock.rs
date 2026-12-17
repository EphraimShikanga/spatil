use smithay::reexports::wayland_server::backend::ObjectId;
use spatil_config::parse_hex_color;
use spatil_hud::render::gpu::begin_pass;
use spatil_hud::render::quad::{QuadUniform, hud_mvp};

use super::{FrameDraw, WgpuState};

const LOCK_CLEAR: &str = "#0A0A0C";

#[derive(Debug, Clone, PartialEq)]
pub struct LockView {
    pub surface: Option<ObjectId>,
}

impl WgpuState {
    /// A locked frame: the lock surface stretched over the output, or solid #0A0A0C; nothing else.
    pub(super) fn render_locked(&mut self, lock: &LockView, view: &wgpu::TextureView) {
        let (screen_w, screen_h) = (self.width.max(1) as f32, self.height.max(1) as f32);
        let quad = lock
            .surface
            .as_ref()
            .and_then(|id| self.quads.iter().position(|(qid, _)| qid == id));
        if let Some(idx) = quad {
            let quad = &self.quads[idx].1.quad;
            let mvp = hud_mvp([0.0, 0.0, screen_w, screen_h], screen_w, screen_h);
            self.queue.write_buffer(&quad.uniform_buffer, 0, bytemuck::cast_slice(&[QuadUniform::flat(mvp, quad, 1.0)]));
        }
        let cursor_drawn = self.prepare_cursor();
        let clear = parse_hex_color(LOCK_CLEAR);
        let night_light = self.prepare_night_light();
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("Lock Encoder") });
        {
            let mut pass = begin_pass(&mut encoder, "Lock Pass", view, &self.depth_texture_view, clear);
            if let Some(idx) = quad {
                pass.set_pipeline(&self.hud.quads.pipeline);
                self.hud.quads.bind(&mut pass);
                self.hud.quads.draw(&mut pass, 0, &self.quads[idx].1.quad.bind_group);
            }
            if cursor_drawn {
                self.draw_cursor(&mut pass);
            }
            self.draw_night_light(&mut pass, night_light);
        }
        self.queue.submit(std::iter::once(encoder.finish()));
        self.last_frame = FrameDraw {
            night_light,
            cursor: cursor_drawn,
            locked: true,
            solid: quad.is_none(),
            lock_surfaces: usize::from(quad.is_some()),
            ..FrameDraw::default()
        };
    }
}
