//! Frame callbacks per output: each surface hears from the output it covers most.

use std::time::Duration;

use smithay::backend::renderer::element::{
    Id, RenderElementPresentationState, RenderElementState, RenderElementStates,
    default_primary_scanout_output_compare,
};
use smithay::desktop::PopupManager;
use smithay::desktop::utils::{send_frames_surface_tree, surface_primary_scanout_output, update_surface_primary_scanout_output};
use smithay::output::Output;
use smithay::reexports::wayland_server::Resource;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::Transform as BufferTransform;
use smithay::wayland::compositor::{SurfaceData, TraversalAction, send_surface_state, with_surface_tree_downward};
use smithay::wayland::fractional_scale::with_fractional_scale;

use crate::outputs::quad_view_fraction;
use crate::scene::components::{Transform, WaylandSurface};
use crate::state::SpatilState;

/// A surface on no output, or hidden behind focused windows, still hears this often.
pub const SLOW_FRAME_INTERVAL: Duration = Duration::from_millis(250);

/// Marks `area` pixels of `surface`'s tree as shown on `output`, then sends the callbacks due.
fn send_tree(surface: &WlSurface, output: &Output, area: usize, time: Duration) {
    let mut states = RenderElementStates::default();
    if area > 0 {
        with_surface_tree_downward(
            surface,
            (),
            |_, _, _| TraversalAction::DoChildren(()),
            |s, _, _| {
                let shown = RenderElementState {
                    visible_area: area,
                    presentation_state: RenderElementPresentationState::Rendering { reason: None },
                };
                states.states.insert(Id::from_wayland_resource(s), shown);
            },
            |_, _, _| true,
        );
    }
    with_surface_tree_downward(
        surface,
        (),
        |_, _, _| TraversalAction::DoChildren(()),
        |s, data, _| {
            update_surface_primary_scanout_output(s, output, data, &states, default_primary_scanout_output_compare);
            if area > 0 {
                output.enter(s);
            } else {
                output.leave(s);
            }
            if surface_primary_scanout_output(s, data).as_ref() == Some(output) {
                prefer(s, data, output);
            }
        },
        |_, _, _| true,
    );
    send_frames_surface_tree(surface, output, time, Some(SLOW_FRAME_INTERVAL), surface_primary_scanout_output);
}

/// The scale `output` asks `surface` to draw at: `preferred_buffer_scale` (rounded up) and
/// `wp_fractional_scale_v1`'s. Both are sent only when they change.
fn prefer(surface: &WlSurface, data: &SurfaceData, output: &Output) {
    let scale = output.current_scale();
    send_surface_state(surface, data, scale.integer_scale(), BufferTransform::Normal);
    with_fractional_scale(data, |f| f.set_preferred_scale(scale.fractional_scale()));
}

/// `surface`'s tree is asked for `output`'s scale now, before it is shown anywhere.
pub fn prefer_output(surface: &WlSurface, output: &Output) {
    with_surface_tree_downward(
        surface,
        (),
        |_, _, _| TraversalAction::DoChildren(()),
        |s, data, _| prefer(s, data, output),
        |_, _, _| true,
    );
}

/// `surface`'s tree was not shown on `output`: if `output` was where it showed most, it is
/// no longer.
pub fn forget_output_on(surface: &WlSurface, output: &Output) {
    let states = RenderElementStates::default();
    with_surface_tree_downward(
        surface,
        (),
        |_, _, _| TraversalAction::DoChildren(()),
        |s, data, _| {
            update_surface_primary_scanout_output(s, output, data, &states, default_primary_scanout_output_compare);
            output.leave(s);
        },
        |_, _, _| true,
    );
}

impl SpatilState {
    /// After output `index`'s frame. Nothing goes out while it is off.
    pub fn send_frame_callbacks(&self, index: usize) {
        let Some(slot) = self.outputs.get(index) else { return };
        if !slot.power.on {
            return;
        }
        let output = slot.output.clone();
        let full = slot.render_size.0 as usize * slot.render_size.1 as usize;
        let view_proj = slot.camera.build_view_projection_matrix();
        let locked = self.session_locked();
        let time = self.start_time.elapsed();
        let covered = self.glass_covers(slot.name());
        let area = |surface: &WlSurface, hidden: bool| -> usize {
            if locked || hidden {
                return 0;
            }
            let Some(entity) = self.entity_for_surface(&surface.id()) else { return 0 };
            let shown = self.world.get::<&WaylandSurface>(entity).is_ok_and(|s| s.visible);
            let Ok(transform) = self.world.get::<&Transform>(entity) else { return 0 };
            if !shown {
                return 0;
            }
            (quad_view_fraction(transform.world_matrix, view_proj) * full as f32) as usize
        };
        for toplevel in &self.toplevels {
            let root = toplevel.wl_surface();
            let hidden = self.entity_for_surface(&root.id()).is_some_and(|e| {
                let window = self.family_root(e);
                self.is_modelled(window) || covered && !self.is_raised(window)
            });
            send_tree(root, &output, area(root, hidden), time);
            for (popup, _) in PopupManager::popups_for_surface(root) {
                let surface = popup.wl_surface();
                send_tree(surface, &output, area(surface, hidden), time);
            }
        }
        let primary = index == 0;
        let here = crate::state::layers::layer_surfaces_on(&output);
        for surface in self.layer_surfaces() {
            let shown = here.contains(&surface) && !locked;
            send_tree(&surface, &output, if shown { full } else { 0 }, time);
        }
        if let Some(surface) = slot.lock.surface.as_ref().map(|l| l.wl_surface().clone()) {
            send_tree(&surface, &output, if locked { full } else { 0 }, time);
        }
        if let Some(surface) = self.client_cursor_surface() {
            let here = self.outputs.index_at(self.pointer_location) == Some(index);
            send_tree(&surface, &output, if here { full } else { 0 }, time);
        }
        if let Some(surface) = self.ime_popup_surface() {
            send_tree(&surface, &output, if primary { full } else { 0 }, time);
        }
    }
}
