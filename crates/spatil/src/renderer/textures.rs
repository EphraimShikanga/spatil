use smithay::reexports::wayland_server::backend::ObjectId;
use spatil_services::tray::TrayPixmap;
use spatil_hud::render::texture::TexturedQuad;

use super::WgpuState;

/// A committed surface's textured quad, with the bind group that casts its shadow.
pub struct SurfaceQuad {
    pub quad: TexturedQuad,
    pub shadow_bind_group: wgpu::BindGroup,
    /// Nobody else has its texture: it can take the app's next picture.
    ours: bool,
}

/// What you're choosing.
pub struct Choice {
    /// Its windows' surfaces.
    pub lit: Vec<ObjectId>,
    /// If it is a workspace.
    pub village: Option<u32>,
    /// The output whose screen has the name, below all of it. None: under the window, in the world.
    pub below_all_on: Option<String>,
}

/// The most pictures, and bytes of them, that wait for the next frame to take them along.
const UNSENT_PICTURES: u32 = 32;
const UNSENT_BYTES: u64 = 8 << 20;

/// Pictures copied for the GPU since something was last submitted. wgpu keeps each copy, and the
/// texture it replaced, until then.
#[derive(Default)]
pub struct Unsent {
    pictures: u32,
    bytes: u64,
}

impl Unsent {
    /// Counts one more; true when they shouldn't wait any longer.
    fn add(&mut self, bytes: u64) -> bool {
        self.pictures += 1;
        self.bytes += bytes;
        self.pictures >= UNSENT_PICTURES || self.bytes >= UNSENT_BYTES
    }
}

impl WgpuState {
    /// Sends what was copied without waiting for a frame, which at rest may never come.
    pub fn send_pictures(&mut self) {
        self.unsent = Unsent::default();
        self.queue.submit([]);
    }

    pub fn upload_shm_texture(
        &mut self,
        id: ObjectId,
        width: u32,
        height: u32,
        stride: u32,
        bytes: &[u8],
        has_alpha: bool,
    ) {
        self.copy_picture(id, (width, height), stride, bytes, has_alpha, None);
    }

    /// Puts an app's picture on its surface's quad: `pieces` of it, if the rest is there already.
    /// Returns the bytes copied, and whether that was less than all of it.
    pub fn copy_picture(
        &mut self,
        id: ObjectId,
        (width, height): (u32, u32),
        stride: u32,
        bytes: &[u8],
        has_alpha: bool,
        pieces: Option<&[[u32; 4]]>,
    ) -> (u64, bool) {
        let whole = [[0, 0, width, height]];
        let kept = self.quads.iter().find(|(qid, _)| *qid == id).map(|(_, surface)| surface).filter(|surface| {
            surface.ours && (surface.quad.width, surface.quad.height, surface.quad.has_alpha) == (width, height, has_alpha)
        });
        let pieces = pieces.filter(|_| kept.is_some());
        match kept {
            Some(surface) => {
                for piece in pieces.unwrap_or(&whole) {
                    surface.quad.write(&self.queue, bytes, stride, *piece);
                }
            }
            None => {
                let quad = self.hud.quads.texture(&self.device, &self.queue, width, height, stride, bytes, has_alpha);
                self.set_quad(id, quad, true);
            }
        }
        let copied = pieces.unwrap_or(&whole).iter().map(|[_, _, w, h]| u64::from(*w) * u64::from(*h) * 4).sum();
        if self.unsent.add(copied) {
            self.send_pictures();
        }
        (copied, pieces.is_some())
    }

    /// Attaches a previously imported dmabuf texture (keyed by `wl_buffer` id) to a
    /// surface's quad. Returns `false` if no imported texture exists for that buffer.
    pub fn attach_dmabuf_texture(&mut self, surface_id: ObjectId, buffer_id: &ObjectId) -> bool {
        let Some((texture, width, height, uv_scale, has_alpha)) =
            self.dmabuf_textures.get(buffer_id)
        else {
            return false;
        };
        let quad = TexturedQuad::from_wgpu_texture(
            &self.device,
            &self.hud.quads.bind_group_layout,
            texture.clone(),
            *width,
            *height,
            *uv_scale,
            *has_alpha,
        );
        self.set_quad(surface_id, quad, false);
        true
    }

    pub fn remove_dmabuf_texture(&mut self, buffer_id: &ObjectId) {
        self.dmabuf_textures.remove(buffer_id);
    }

    pub fn set_orb_art(&mut self, art: Option<&TrayPixmap>) {
        let art = art.map(|a| (a.width, a.height, a.bgra.as_slice()));
        self.orb_pipeline.set_art(&self.device, &self.queue, art);
    }

    pub fn upload_cursor_image(&mut self, key: String, width: u32, height: u32, bgra: &[u8]) {
        let quad = self.hud.quads.texture(&self.device, &self.queue, width, height, width * 4, bgra, true);
        self.cursor_images.insert(key, quad);
    }

    pub fn remove_texture(&mut self, id: &ObjectId) {
        self.quads.retain(|(qid, _)| qid != id);
        self.remove_back(id);
    }

    pub fn has_quad(&self, id: &ObjectId) -> bool {
        self.quads.iter().any(|(qid, _)| qid == id)
    }

    /// Whether what a surface shows could be see-through in places.
    pub(crate) fn has_alpha(&self, id: &ObjectId) -> bool {
        self.quads.iter().find(|(qid, _)| qid == id).is_none_or(|(_, q)| q.quad.has_alpha)
    }

    pub fn has_back(&self, id: &ObjectId) -> bool {
        self.backs.iter().any(|(qid, _)| qid == id)
    }

    pub fn set_back(&mut self, id: ObjectId, label: &TrayPixmap) {
        let quad = self.hud.quads.texture(&self.device, &self.queue, label.width, label.height, label.width * 4, &label.bgra, true);
        self.backs.push((id, quad));
    }

    pub fn set_choice(&mut self, choice: Choice, name: &TrayPixmap) {
        let quad = self.hud.quads.texture(&self.device, &self.queue, name.width, name.height, name.width * 4, &name.bgra, true);
        (self.choice, self.choosing) = (Some((choice, quad)), true);
    }

    pub fn forget_backs(&mut self) {
        self.backs.clear();
    }

    pub fn remove_back(&mut self, id: &ObjectId) {
        self.backs.retain(|(qid, _)| qid != id);
    }

    pub(super) fn surface_quad(&self, quad: TexturedQuad, ours: bool) -> SurfaceQuad {
        let shadow_bind_group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("quad shadow bind group"),
            layout: &self.shadow_pipeline.quad_bind_group_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: quad.uniform_buffer.as_entire_binding(),
            }],
        });
        SurfaceQuad { quad, shadow_bind_group, ours }
    }

    fn set_quad(&mut self, id: ObjectId, quad: TexturedQuad, ours: bool) {
        let quad = self.surface_quad(quad, ours);
        if let Some(existing) = self.quads.iter_mut().find(|(qid, _)| *qid == id) {
            existing.1 = quad;
        } else {
            self.quads.push((id, quad));
        }
    }

    pub fn set_quad_crop(&mut self, id: &ObjectId, crop: [f32; 4]) {
        if let Some((_, quad)) = self.quads.iter_mut().find(|(qid, _)| qid == id) {
            quad.quad.crop = crop;
        }
    }
}

#[cfg(test)]
#[path = "../tests/renderer/textures.rs"]
mod tests;
