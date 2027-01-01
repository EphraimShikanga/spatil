//! The line on a window whose app doesn't answer.

use cgmath::{EuclideanSpace, InnerSpace, Matrix4, Vector3};
use smithay::reexports::wayland_server::backend::ObjectId;
use spatil_hud::render::quad::QuadUniform;
use spatil_hud::render::texture::TexturedQuad;
use spatil_services::tray::TrayPixmap;
use spatil_world::landing::Window;

use super::WgpuState;
use super::frame::View;
use crate::scene::systems::POPUP_LIFT;
use crate::state::frozen_plate::{AROUND, place};

pub struct FrozenLine {
    pub(super) id: ObjectId,
    /// The output whose glass its window is on.
    pub(super) on: Option<String>,
    /// How much of it, and of the dark on its window, shows.
    pub(super) shown: f32,
    larger: f32,
    size: [f32; 2],
    /// The screen's pixels to one of the window's.
    scale: f32,
    pub(super) picture: Option<TexturedQuad>,
}

impl WgpuState {
    pub(crate) fn add_frozen(&mut self, id: ObjectId) {
        self.frozen_lines.push(FrozenLine { id, on: None, shown: 0.0, larger: 1.0, size: [1.0; 2], scale: 1.0, picture: None });
    }

    pub(crate) fn keep_frozen(&mut self, ids: &[ObjectId]) {
        self.frozen_lines.retain(|line| ids.contains(&line.id));
    }

    pub(crate) fn place_frozen(&mut self, id: &ObjectId, on: Option<&str>, shown: f32, larger: f32, size: [f32; 2], scale: f32) {
        if let Some(line) = self.frozen_lines.iter_mut().find(|line| line.id == *id) {
            (line.on, line.shown, line.larger, line.size, line.scale) = (on.map(str::to_string), shown, larger, size, scale);
        }
    }

    pub(crate) fn set_frozen_picture(&mut self, id: &ObjectId, picture: &TrayPixmap) {
        let quad = self.hud.quads.texture(&self.device, &self.queue, picture.width, picture.height, picture.width * 4, &picture.bgra, true);
        if let Some(line) = self.frozen_lines.iter_mut().find(|line| line.id == *id) {
            line.picture = Some(quad);
        }
    }

    /// Puts line `index` on its window, `px` pixels large. False if there is nothing to see of it.
    pub(super) fn prepare_frozen(&self, index: usize, view: &View, model: &Matrix4<f32>, px: (u32, u32), alpha: f32) -> bool {
        let line = &self.frozen_lines[index];
        let Some(quad) = line.picture.as_ref().filter(|_| line.shown > 0.001) else { return false };
        let window = Window::drawn(model, px.0);
        let (corner, k) = place([px.0 as f32, px.1 as f32], line.size, line.larger);
        // On the glass it keeps to whole pixels of the screen.
        let whole = |at: f32| if line.on.is_some() { (at * line.scale).round() / line.scale } else { at };
        let size = line.size.map(|side| (side + 2.0 * AROUND) * k);
        let corner = corner.map(|at| whole(at) - AROUND * k);
        let (right, down) = (corner[0] + (size[0] - px.0 as f32) / 2.0, corner[1] + (size[1] - px.1 as f32) / 2.0);
        let model = Matrix4::from_translation(window.centre + window.rotation * Vector3::new(right * window.pixel, -down * window.pixel, 0.0))
            * Matrix4::from(window.rotation)
            * Matrix4::from_nonuniform_scale(size[0] * window.pixel, size[1] * window.pixel, 1.0);
        let model = if line.on.is_some() { model } else { nearer(view.eye.to_vec(), window.centre) * model };
        let uniform = QuadUniform { model: model.into(), ..QuadUniform::flat(view.view_proj * model, quad, alpha * line.shown) };
        self.queue.write_buffer(&quad.uniform_buffer, 0, bytemuck::cast_slice(&[uniform]));
        true
    }
}

/// In front of the window and its menus, yet drawn at the same spot, which is where it is pressed:
/// shrunk towards the eye, everything stays where the eye sees it.
fn nearer(eye: Vector3<f32>, centre: Vector3<f32>) -> Matrix4<f32> {
    let lift = (4.0 * POPUP_LIFT / (eye - centre).magnitude()).min(0.5);
    Matrix4::from_translation(eye) * Matrix4::from_scale(1.0 - lift) * Matrix4::from_translation(-eye)
}

#[cfg(test)]
#[path = "../tests/renderer/frozen.rs"]
mod tests;
