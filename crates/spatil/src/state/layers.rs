use smithay::desktop::{PopupManager, WindowSurfaceType, layer_map_for_output};
use smithay::reexports::wayland_server::Resource;
use smithay::reexports::wayland_server::backend::ObjectId;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{IsAlive, Logical, Point, SERIAL_COUNTER};
use smithay::wayland::compositor::with_states;
use smithay::wayland::shell::wlr_layer::{
    KeyboardInteractivity, Layer as WlrLayer, LayerSurfaceData,
};

use crate::renderer::{HudQuad, SurfaceQuad};
use crate::state::SpatilState;
use crate::state::subsurfaces::surface_stack;

const HIT_ORDER: [WlrLayer; 2] = [WlrLayer::Overlay, WlrLayer::Top];
const DRAW_ORDER: [WlrLayer; 2] = [WlrLayer::Top, WlrLayer::Overlay];

impl SpatilState {
    pub fn layer_commit_target(&mut self, surface: &WlSurface) -> Option<ObjectId> {
        let output = self.primary_output()?;
        let layer_surface = {
            let mut map = layer_map_for_output(&output);
            map.arrange();
            map.layer_for_surface(
                surface,
                WindowSurfaceType::TOPLEVEL | WindowSurfaceType::SUBSURFACE,
            )?
            .layer_surface()
            .clone()
        };

        let root = layer_surface.wl_surface().clone();
        let configured = with_states(&root, |states| {
            states
                .data_map
                .get::<LayerSurfaceData>()
                .is_some_and(|data| data.lock().unwrap().initial_configure_sent)
        });
        if !configured {
            layer_surface.send_configure();
            self.refresh_layer_focus();
        }

        Some(root.id())
    }

    pub fn update_hud_layout(&mut self) {
        let mut layout: Vec<HudQuad> = Vec::new();
        if let Some(output) = self.primary_output() {
            let mut map = layer_map_for_output(&output);
            map.cleanup();
            for layer in DRAW_ORDER {
                for mapped in map.layers_on(layer) {
                    let Some(geo) = map.layer_geometry(mapped) else {
                        continue;
                    };
                    let surface = mapped.wl_surface();
                    self.push_hud_tree(&mut layout, surface, (geo.loc.x, geo.loc.y));
                    for (popup, location) in PopupManager::popups_for_surface(surface) {
                        let offset = location - popup.geometry().loc;
                        self.push_hud_tree(&mut layout, popup.wl_surface(), (geo.loc.x + offset.x, geo.loc.y + offset.y));
                    }
                }
            }
        }
        // The candidate window draws over every layer, never behind the 3D scene.
        if let (Some(rect), Some(surface)) = (self.ime_popup_rect(), self.ime_popup_surface()) {
            layout.push(HudQuad { id: surface.id(), rect });
        }
        self.wgpu_state.hud_layout = layout;
    }

    /// The surface and its mapped subsurfaces, bottom to top, from `origin` in screen pixels.
    fn push_hud_tree(&self, layout: &mut Vec<HudQuad>, surface: &WlSurface, origin: (i32, i32)) {
        for layered in surface_stack(surface, None).into_iter().filter(|l| l.mapped) {
            let id = layered.surface.id();
            let at = ((origin.0 + layered.offset.0) as f32, (origin.1 + layered.offset.1) as f32);
            if let Some(rect) = self.hud_rect(&id, at) {
                layout.push(HudQuad { id, rect });
            }
        }
    }

    fn hud_rect(&self, id: &ObjectId, origin: (f32, f32)) -> Option<[f32; 4]> {
        let (_, SurfaceQuad { quad, .. }) = self.wgpu_state.quads.iter().find(|(qid, _)| qid == id)?;
        Some([origin.0, origin.1, quad.width as f32, quad.height as f32])
    }

    pub fn layer_surface_under(
        &self,
        point: Point<f64, Logical>,
    ) -> Option<(WlSurface, Point<f64, Logical>)> {
        let output = self.primary_output()?;
        let map = layer_map_for_output(&output);
        for layer in HIT_ORDER {
            let Some(mapped) = map.layer_under(layer, point) else {
                continue;
            };
            let Some(geo) = map.layer_geometry(mapped) else {
                continue;
            };
            let local = point - geo.loc.to_f64();
            if let Some((surface, offset)) = mapped.surface_under(local, WindowSurfaceType::ALL) {
                return Some((surface, local - offset.to_f64()));
            }
        }
        None
    }

    pub fn layer_accepts_focus(&self, surface: &WlSurface) -> bool {
        self.primary_output().is_some_and(|output| {
            layer_map_for_output(&output)
                .layer_for_surface(surface, WindowSurfaceType::ALL)
                .is_some_and(|layer| layer.can_receive_keyboard_focus())
        })
    }

    pub fn exclusive_layer(&self) -> Option<WlSurface> {
        let output = self.primary_output()?;
        let map = layer_map_for_output(&output);
        for layer in HIT_ORDER {
            let found = map.layers_on(layer).rev().find(|mapped| {
                mapped.cached_state().keyboard_interactivity == KeyboardInteractivity::Exclusive
            });
            if let Some(mapped) = found {
                return Some(mapped.wl_surface().clone());
            }
        }
        None
    }

    pub fn refresh_layer_focus(&mut self) {
        if self.session_locked() {
            return;
        }
        let Some(keyboard) = self.seat.get_keyboard() else {
            return;
        };
        let current = keyboard.current_focus();
        let serial = SERIAL_COUNTER.next_serial();

        if let Some(exclusive) = self.exclusive_layer() {
            if current.as_ref() != Some(&exclusive) {
                keyboard.set_focus(self, Some(exclusive), serial);
            }
            return;
        }

        if current.is_some_and(|surface| surface.alive()) {
            return;
        }
        let fallback = self.toplevels.last().map(|t| t.wl_surface().clone());
        keyboard.set_focus(self, fallback, serial);
    }

    pub fn despawn_layer_popups(&mut self, root: &WlSurface) {
        let doomed: Vec<ObjectId> = PopupManager::popups_for_surface(root)
            .map(|(popup, _)| popup.wl_surface().id())
            .collect();
        for id in doomed {
            self.wgpu_state.remove_texture(&id);
        }
    }

    pub fn layer_surfaces(&self) -> Vec<WlSurface> {
        let mut surfaces = Vec::new();
        let Some(output) = self.primary_output() else {
            return surfaces;
        };
        let map = layer_map_for_output(&output);
        for mapped in map.layers() {
            let surface = mapped.wl_surface();
            surfaces.push(surface.clone());
            for (popup, _) in PopupManager::popups_for_surface(surface) {
                surfaces.push(popup.wl_surface().clone());
            }
        }
        surfaces
    }

    pub fn rearrange_layers(&mut self) {
        if let Some(output) = self.primary_output() {
            layer_map_for_output(&output).arrange();
        }
    }
}
