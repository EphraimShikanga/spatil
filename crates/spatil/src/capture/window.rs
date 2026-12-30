//! A window on its own, straight from the front, at its own size: wherever it stands in the world.

use hecs::Entity;
use smithay::reexports::wayland_server::backend::ObjectId;

use crate::input::raycast::surface_point;
use crate::input::resize::window_geometry;
use crate::renderer::picture::{FlatCursor, FlatPart};
use crate::scene::components::{Popup, WaylandSurface};
use crate::state::SpatilState;

/// The widest and tallest texture every GPU we run on takes.
const LARGEST: u32 = 8192;

#[derive(Debug, Clone, PartialEq)]
pub struct WindowPicture {
    /// Bottom to top.
    pub parts: Vec<FlatPart>,
    pub cursor: Option<FlatCursor>,
    pub size: (u32, u32),
}

/// `[x, y, w, h]` in logical pixels from the picture's corner, on whole pixels at `k` per one.
pub fn on_pixels(rect: [f64; 4], k: f64) -> [f32; 4] {
    let [x, y, w, h] = rect;
    let (left, top) = ((x * k).round(), (y * k).round());
    [left as f32, top as f32, (w * k).round().max(1.0) as f32, (h * k).round().max(1.0) as f32]
}

/// The buffer's pixels per logical pixel; `fallback` for a buffer that is one stretched pixel.
pub fn sharpness(buffer_width: f64, logical_width: u32, fallback: f64) -> f64 {
    match buffer_width <= 1.0 {
        true => fallback.max(1.0),
        false => (buffer_width / f64::from(logical_width.max(1))).max(1.0),
    }
}

impl SpatilState {
    /// The window whose surface is `id`, with its menus where they cover it.
    pub(crate) fn window_picture(&self, id: &ObjectId, cursor: bool) -> Option<WindowPicture> {
        let entity = self.entity_for_surface(id)?;
        let (surface, logical) = {
            let window = self.world.get::<&WaylandSurface>(entity).ok()?;
            (window.surface.clone(), window.size)
        };
        let (_, root) = self.wgpu_state.quads.iter().find(|(quad, _)| quad == id)?;
        let logical = match logical {
            (0, _) | (_, 0) => (root.quad.width, root.quad.height),
            size => size,
        };
        let geometry = window_geometry(&surface, logical);
        let scale = self.output_under_pointer().map_or(1.0, |o| o.current_scale().fractional_scale());
        let k = sharpness(f64::from(root.quad.width) * f64::from(root.quad.crop[2]), logical.0, scale);
        let largest = f64::from(LARGEST);
        let k = k.min(largest / f64::from(geometry.size.w)).min(largest / f64::from(geometry.size.h));
        let from_corner = |x: f64, y: f64| (x - f64::from(geometry.loc.x), y - f64::from(geometry.loc.y));

        let mut layers: Vec<(f32, ObjectId, (i32, i32), (u32, u32))> = self
            .world
            .query::<(&Popup, &WaylandSurface)>()
            .iter()
            .filter(|(_, (popup, _))| popup.root == entity)
            .map(|(_, (popup, part))| (popup.layer(), part.id.clone(), popup.offset, part.size))
            .collect();
        layers.push((0.0, id.clone(), (0, 0), logical));
        layers.sort_by(|a, b| a.0.total_cmp(&b.0));
        let parts = layers
            .into_iter()
            .filter(|(_, _, _, size)| size.0 > 0 && size.1 > 0)
            .map(|(_, id, offset, size)| {
                let (x, y) = from_corner(f64::from(offset.0), f64::from(offset.1));
                FlatPart { id, rect: on_pixels([x, y, f64::from(size.0), f64::from(size.1)], k) }
            })
            .collect();
        let cursor = cursor.then(|| self.cursor_on(entity)).flatten().map(|(image, x, y)| {
            let ((w, h), (hx, hy)) = image.logical();
            let (x, y) = from_corner(x - f64::from(hx), y - f64::from(hy));
            FlatCursor { source: image.source, rect: on_pixels([x, y, f64::from(w), f64::from(h)], k) }
        });
        let size = |v: i32| ((f64::from(v) * k).round() as u32).clamp(1, LARGEST);
        Some(WindowPicture { parts, cursor, size: (size(geometry.size.w), size(geometry.size.h)) })
    }

    /// The cursor's image and its tip on `window`, in surface pixels, while it points at it.
    fn cursor_on(&self, window: Entity) -> Option<(crate::cursor::CursorImage, f64, f64)> {
        let image = self.cursor.shown.clone()?;
        let over = crate::input::raycast::raycast_entity(self, self.pointer_location)?;
        if self.window_entity(over.entity) != window || self.shows_its_back(over.entity, self.pointer_location) {
            return None;
        }
        let at = surface_point(self, window, self.pointer_location)?;
        Some((image, at.x, at.y))
    }

    /// The window `surface` belongs to, as a capture names it.
    fn window_id_of(&self, surface: &ObjectId) -> Option<ObjectId> {
        let window = self.window_entity(self.entity_for_surface(surface)?);
        self.world.get::<&WaylandSurface>(window).ok().map(|w| w.id.clone())
    }

    /// `surface` showed something new.
    pub(crate) fn picture_changed(&mut self, surface: &smithay::reexports::wayland_server::protocol::wl_surface::WlSurface) {
        use smithay::reexports::wayland_server::Resource;
        if !self.capture.orders.busy() {
            return;
        }
        if let Some(window) = self.window_id_of(&crate::state::subsurfaces::carrier_of(surface).id()) {
            self.capture.orders.touch(&window);
        }
    }
}

#[cfg(test)]
#[path = "../tests/capture/window.rs"]
mod tests;
