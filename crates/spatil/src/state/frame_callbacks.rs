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
/// The same surface while an app captures it: about 60 pictures a second.
const CAPTURED_FRAME_INTERVAL: Duration = Duration::from_millis(16);

/// Marks `area` pixels of `surface`'s tree as shown on `output`, then sends the callbacks due.
fn send_tree(surface: &WlSurface, output: &Output, area: usize, time: Duration, throttle: Duration) {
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
    send_frames_surface_tree(surface, output, time, Some(throttle), surface_primary_scanout_output);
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
    /// A captured window keeps drawing where nobody sees it.
    pub(crate) fn throttle_of(&self, root: &WlSurface) -> Duration {
        let captured = !self.session_locked() && self.capture.orders.busy() && self.captures_surface(root);
        if captured { CAPTURED_FRAME_INTERVAL } else { SLOW_FRAME_INTERVAL }
    }

    /// Whether output `index` shows some of `surface`, a window, a menu or a panel that belongs to `root`.
    pub(crate) fn shows_on(&self, surface: &WlSurface, root: &WlSurface, index: usize) -> bool {
        let Some(slot) = self.outputs.get(index) else { return false };
        if !slot.power.on {
            return false;
        }
        let locked = self.session_locked();
        if slot.lock.surface.as_ref().is_some_and(|lock| lock.wl_surface() == root) {
            return locked;
        }
        if self.ime_popup_surface().as_ref() == Some(root) {
            return index == 0 && !locked;
        }
        if self.entity_for_surface(&root.id()).is_some() {
            return !self.hidden_on(root, slot.name()) && self.area_on(surface, index) > 0;
        }
        !locked && super::layers::layer_surfaces_on(&slot.output).contains(root)
    }

    /// Behind a window that fills the screen, or lent to a model of its workspace.
    fn hidden_on(&self, root: &WlSurface, output: &str) -> bool {
        self.entity_for_surface(&root.id()).is_some_and(|e| {
            let window = self.family_root(e);
            self.is_modelled(window) || self.glass_covers(output) && !self.is_raised(window)
        })
    }

    /// How many pixels of output `index` the window or menu takes.
    fn area_on(&self, surface: &WlSurface, index: usize) -> usize {
        let Some(slot) = self.outputs.get(index).filter(|_| !self.session_locked()) else { return 0 };
        let Some(entity) = self.entity_for_surface(&surface.id()) else { return 0 };
        let shown = self.world.get::<&WaylandSurface>(entity).is_ok_and(|s| s.visible);
        let Ok(transform) = self.world.get::<&Transform>(entity) else { return 0 };
        if !shown {
            return 0;
        }
        let full = slot.render_size.0 as usize * slot.render_size.1 as usize;
        (quad_view_fraction(transform.world_matrix, slot.camera.build_view_projection_matrix()) * full as f32) as usize
    }

    /// With every screen off, captured windows still hear from the output they were last on.
    pub(crate) fn wake_captured_windows(&self) {
        if self.session_locked() {
            return;
        }
        let time = self.start_time.elapsed();
        let Some(output) = self.outputs.primary().map(|s| s.output.clone()) else { return };
        for root in self.toplevels.iter().map(|t| t.wl_surface()).filter(|root| self.captures_surface(root)) {
            send_frames_surface_tree(root, &output, time, Some(CAPTURED_FRAME_INTERVAL), |_, _| None);
        }
    }

    /// Answers the apps output `index` shows, and those no screen shows if the last answer is
    /// `rarely` ago. Nothing goes out while it is off.
    pub fn send_frame_callbacks(&self, index: usize, rarely: Duration) {
        let Some(slot) = self.outputs.get(index) else { return };
        if !slot.power.on {
            return;
        }
        let output = slot.output.clone();
        let full = slot.render_size.0 as usize * slot.render_size.1 as usize;
        let locked = self.session_locked();
        let time = self.start_time.elapsed();
        for toplevel in &self.toplevels {
            let root = toplevel.wl_surface();
            let hidden = self.hidden_on(root, slot.name());
            let area = |surface: &WlSurface| if hidden { 0 } else { self.area_on(surface, index) };
            let throttle = self.throttle_of(root).min(rarely);
            send_tree(root, &output, area(root), time, throttle);
            for (popup, _) in PopupManager::popups_for_surface(root) {
                let surface = popup.wl_surface();
                send_tree(surface, &output, area(surface), time, throttle);
            }
        }
        let primary = index == 0;
        let here = crate::state::layers::layer_surfaces_on(&output);
        for surface in self.layer_surfaces() {
            let shown = here.contains(&surface) && !locked;
            send_tree(&surface, &output, if shown { full } else { 0 }, time, rarely);
        }
        if let Some(surface) = slot.lock.surface.as_ref().map(|l| l.wl_surface().clone()) {
            send_tree(&surface, &output, if locked { full } else { 0 }, time, rarely);
        }
        if let Some(surface) = self.client_cursor_surface() {
            let here = self.outputs.index_at(self.pointer_location) == Some(index);
            send_tree(&surface, &output, if here { full } else { 0 }, time, rarely);
        }
        if let Some(surface) = self.ime_popup_surface() {
            send_tree(&surface, &output, if primary { full } else { 0 }, time, rarely);
        }
    }
}
