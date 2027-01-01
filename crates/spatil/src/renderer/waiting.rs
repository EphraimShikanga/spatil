//! Panels that stand where windows are about to, and the icon on its way to one.

use cgmath::{Matrix4, One, Quaternion, Vector3, Zero};
use spatil_hud::render::quad::{QuadUniform, hud_mvp};
use spatil_hud::render::texture::TexturedQuad;
use spatil_services::tray::TrayPixmap;
use spatil_world::landing::Window;

use crate::scene::systems::POPUP_LIFT;
use super::textures::SurfaceQuad;
use super::{RenderTarget, WgpuState};

/// On an output's glass: later than what has a lower rank.
pub struct RaisedPanel {
    pub output: String,
    pub rank: f32,
}

/// How a panel's icon and words are drawn on it.
#[derive(Clone, Copy)]
pub struct Label {
    /// Their pixels to one of the window's.
    pub per_pixel: f32,
    /// The screen's pixels to one of the window's, if they are to keep to whole ones.
    pub whole_pixels: Option<f32>,
}

pub struct WaitingPanel {
    pub number: u32,
    pub window: Window,
    /// 0 to 1.
    pub shown: f32,
    /// How much of its icon and words shows, 0 to 1.
    pub words: f32,
    pub failed: bool,
    pub raised: Option<RaisedPanel>,
    pub label: Label,
    pub(super) plate: SurfaceQuad,
    /// While it waits, and once it has failed.
    pub(super) labels: [Option<TexturedQuad>; 2],
}

impl WaitingPanel {
    pub(super) fn picture(&self) -> Option<&TexturedQuad> {
        self.labels[self.failed as usize].as_ref()
    }

    /// The label's size, in label pixels.
    pub fn label_size(&self) -> Option<[u32; 2]> {
        self.labels[0].as_ref().map(|label| [label.width, label.height])
    }

    pub(crate) fn model(&self) -> Matrix4<f32> {
        // Just behind the window that takes its place in the world.
        let behind = if self.raised.is_some() { 0.0 } else { POPUP_LIFT };
        Matrix4::from_translation(self.window.centre - self.window.normal() * behind)
            * Matrix4::from(self.window.rotation)
            * Matrix4::from_nonuniform_scale(self.window.size[0], self.window.size[1], 1.0)
    }
}

/// A picked app's icon between the drawer and its panel.
pub struct FlyingIcon {
    pub output: String,
    /// In that output's logical pixels.
    pub rect: [f32; 4],
    pub alpha: f32,
    quad: TexturedQuad,
}

impl WgpuState {
    pub fn add_waiting(&mut self, number: u32) {
        let window = Window { centre: Vector3::zero(), rotation: Quaternion::one(), size: [1e-3; 2], pixel: 1.0 };
        let label = Label { per_pixel: 1.0, whole_pixels: None };
        let plate = self.hud.quads.texture(&self.device, &self.queue, 1, 1, 4, &[255; 4], false);
        let plate = self.surface_quad(plate, false);
        self.waiting.push(WaitingPanel { number, window, shown: 0.0, words: 0.0, failed: false, raised: None, label, plate, labels: [None, None] });
    }

    pub fn set_waiting_label(&mut self, number: u32, failed: bool, label: &TrayPixmap) {
        let quad = self.hud.quads.texture(&self.device, &self.queue, label.width, label.height, label.width * 4, &label.bgra, true);
        if let Some(panel) = self.waiting.iter_mut().find(|panel| panel.number == number) {
            panel.labels[failed as usize] = Some(quad);
        }
    }

    /// Lifts the HUD's icon `key` off, from `rect` on `output`. False if it hasn't been drawn yet.
    pub fn fly_icon(&mut self, key: &str, output: String, rect: [f32; 4]) -> bool {
        self.flying_icon = self.hud.tray_icons.get(key).map(|icon| FlyingIcon {
            output,
            rect,
            alpha: 1.0,
            quad: TexturedQuad::from_wgpu_texture(
                &self.device,
                &self.hud.quads.bind_group_layout,
                icon.texture.clone(),
                icon.width,
                icon.height,
                icon.uv_scale,
                icon.has_alpha,
            ),
        });
        self.flying_icon.is_some()
    }

    pub(super) fn prepare_flying_icon(&self, target: &RenderTarget) -> bool {
        let Some(icon) = self.flying_icon.as_ref().filter(|icon| icon.output == target.name && icon.alpha > 0.001) else { return false };
        let (width, height) = target.logical();
        let uniform = QuadUniform::flat(hud_mvp(icon.rect, width, height), &icon.quad, icon.alpha);
        self.queue.write_buffer(&icon.quad.uniform_buffer, 0, bytemuck::cast_slice(&[uniform]));
        true
    }

    pub(super) fn draw_flying_icon(&self, pass: &mut wgpu::RenderPass<'_>) {
        if let Some(icon) = &self.flying_icon {
            pass.set_pipeline(&self.hud.quads.pipeline);
            self.hud.quads.bind(pass);
            self.hud.quads.draw(pass, 0, &icon.quad.bind_group);
        }
    }
}
