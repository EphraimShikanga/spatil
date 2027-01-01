//! Frame callbacks per output: each surface hears from the output it covers most.

use std::time::{Duration, Instant};

use cgmath::Matrix4;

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
use smithay::wayland::compositor::{SurfaceAttributes, SurfaceData, TraversalAction, send_surface_state, with_states, with_surface_tree_downward};
use smithay::wayland::fractional_scale::with_fractional_scale;

use crate::outputs::quad_view_fraction;
use crate::scene::components::{Transform, WaylandSurface};
use crate::state::SpatilState;

/// Apps that nobody sees are asked for a picture this often, all at the same moments.
const HIDDEN_FRAME_INTERVAL: Duration = Duration::from_secs(1);
/// The same surface while an app captures it: about 60 pictures a second.
const CAPTURED_FRAME_INTERVAL: Duration = Duration::from_millis(16);
/// While something moves, a window counts as coming into view this much further out than the
/// screen's edge: twice as wide, twice as high.
const ABOUT_TO_SHOW: f32 = 2.0;

/// How long ago the last moment for hidden windows was.
fn since_the_moment(time: Duration) -> Duration {
    Duration::from_nanos((time.as_nanos() % HIDDEN_FRAME_INTERVAL.as_nanos()) as u64)
}

/// Whether an app waits for an answer about some of `surface`'s tree.
fn waits(surface: &WlSurface) -> bool {
    let mut waits = false;
    with_surface_tree_downward(
        surface,
        (),
        |_, _, _| TraversalAction::DoChildren(()),
        |_, states, _| waits |= !states.cached_state.get::<SurfaceAttributes>().current().frame_callbacks.is_empty(),
        |_, _, _| true,
    );
    waits
}

/// Marks `area` pixels of `surface`'s tree as shown on `output`, then sends the callbacks due. True:
/// some are left for later.
fn send_tree(surface: &WlSurface, output: &Output, area: usize, time: Duration, throttle: Duration) -> bool {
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
    waits(surface)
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
    fn needed_unseen(&self, root: &WlSurface) -> bool {
        !self.session_locked() && self.capture.orders.busy() && self.captures_surface(root)
    }

    /// An app gets its answer about a hidden surface of `root` if the last was longer ago.
    fn throttle_of(&self, root: &WlSurface, time: Duration) -> Duration {
        if self.needed_unseen(root) { CAPTURED_FRAME_INTERVAL } else { since_the_moment(time) }
    }

    /// When an app is answered next that draws `root` where nobody sees it.
    pub(crate) fn next_answer(&self, root: &WlSurface) -> Instant {
        let wait = match self.needed_unseen(root) {
            true => CAPTURED_FRAME_INTERVAL,
            false => HIDDEN_FRAME_INTERVAL - since_the_moment(self.start_time.elapsed()),
        };
        Instant::now() + wait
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

    /// Not drawn on `output`: behind what covers it, on another screen's glass, or lent to a model
    /// of its workspace.
    fn hidden_on(&self, root: &WlSurface, output: &str) -> bool {
        self.entity_for_surface(&root.id()).is_some_and(|e| {
            let window = self.family_root(e);
            if self.is_modelled(window) {
                return true;
            }
            match self.over_the_world(window, output) {
                Some(0) => self.fullscreen_covers(output) || self.glass_is_solid(output),
                Some(_) => false,
                // What closes is drawn to its end, and what opens in front leaves the glass in sight.
                None => !self.is_leaving(window) && (self.fullscreen_covers(output) || self.fullscreen_on(output).is_none()),
            }
        })
    }

    /// How many pixels of output `index` the window or menu takes.
    fn area_on(&self, surface: &WlSurface, index: usize) -> usize {
        self.area_in(surface, index, |view| view)
    }

    /// The same for what `of` makes of the output's view.
    fn area_in(&self, surface: &WlSurface, index: usize, of: impl Fn(Matrix4<f32>) -> Matrix4<f32>) -> usize {
        let Some(slot) = self.outputs.get(index).filter(|_| !self.session_locked()) else { return 0 };
        let Some(entity) = self.entity_for_surface(&surface.id()) else { return 0 };
        let shown = self.world.get::<&WaylandSurface>(entity).is_ok_and(|s| s.visible);
        let Ok(transform) = self.world.get::<&Transform>(entity) else { return 0 };
        if !shown {
            return 0;
        }
        let full = slot.render_size.0 as usize * slot.render_size.1 as usize;
        (quad_view_fraction(transform.world_matrix, of(slot.camera.build_view_projection_matrix())) * full as f32) as usize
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

    /// Before output `index` is drawn: windows nobody saw until now and that come into view are
    /// asked for a picture at once, so that an old one isn't what you see.
    pub(crate) fn greet_returning(&mut self, index: usize) {
        let Some(slot) = self.outputs.get_mut(index).filter(|slot| slot.power.on) else { return };
        let (view, output, name) = (slot.camera.build_view_projection_matrix(), slot.output.clone(), slot.info.name.clone());
        let turns = slot.painting.seen_from.replace(view) != Some(view);
        let reach = if turns || self.windows_move() { ABOUT_TO_SHOW } else { 1.0 };
        let wider = |view: Matrix4<f32>| Matrix4::from_nonuniform_scale(1.0 / reach, 1.0 / reach, 1.0) * view;
        let time = self.start_time.elapsed();
        let mut greeted = false;
        for toplevel in &self.toplevels {
            let root = toplevel.wl_surface();
            let unseen = with_states(root, |states| surface_primary_scanout_output(root, states)).is_none();
            if !unseen || self.hidden_on(root, &name) || self.area_in(root, index, wider) == 0 {
                continue;
            }
            let menus = PopupManager::popups_for_surface(root).map(|(popup, _)| popup.wl_surface().clone());
            for surface in std::iter::once(root.clone()).chain(menus) {
                if waits(&surface) {
                    send_frames_surface_tree(&surface, &output, time, Some(Duration::ZERO), |_, _| None);
                    greeted = true;
                }
            }
        }
        if greeted && let Err(err) = self.display_handle.flush_clients() {
            tracing::warn!("apps don't hear yet that they are seen: {err}");
        }
    }

    /// Answers the apps output `index` shows, and those no screen shows if it is time. Nothing goes
    /// out while it is off.
    pub fn send_frame_callbacks(&mut self, index: usize) {
        let Some(slot) = self.outputs.get(index) else { return };
        if !slot.power.on {
            return;
        }
        let output = slot.output.clone();
        let full = slot.render_size.0 as usize * slot.render_size.1 as usize;
        let locked = self.session_locked();
        let time = self.start_time.elapsed();
        let moment = since_the_moment(time);
        // Those left would wait for ever on a screen that rests.
        let mut left: Option<Instant> = None;
        let mut wait_for = |at: Instant| left = Some(left.map_or(at, |left| left.min(at)));
        for toplevel in &self.toplevels {
            let root = toplevel.wl_surface();
            let hidden = self.hidden_on(root, slot.name());
            let area = |surface: &WlSurface| if hidden { 0 } else { self.area_on(surface, index) };
            let throttle = self.throttle_of(root, time);
            let mut waits = send_tree(root, &output, area(root), time, throttle);
            for (popup, _) in PopupManager::popups_for_surface(root) {
                let surface = popup.wl_surface();
                waits |= send_tree(surface, &output, area(surface), time, throttle);
            }
            if waits {
                wait_for(self.next_answer(root));
            }
        }
        let mut others = Vec::new();
        let here = crate::state::layers::layer_surfaces_on(&output);
        for surface in self.layer_surfaces() {
            let shown = here.contains(&surface) && !locked;
            others.push((surface, shown));
        }
        others.extend(slot.lock.surface.as_ref().map(|lock| (lock.wl_surface().clone(), locked)));
        others.extend(self.client_cursor_surface().map(|surface| (surface, self.outputs.index_at(self.pointer_location) == Some(index))));
        others.extend(self.ime_popup_surface().map(|surface| (surface, index == 0)));
        for (surface, shown) in others {
            if send_tree(&surface, &output, if shown { full } else { 0 }, time, moment) {
                wait_for(self.next_answer(&surface));
            }
        }
        if let Some(at) = left {
            self.answer_apps_at(at);
        }
    }
}

#[cfg(test)]
#[path = "../tests/state/frame_callbacks.rs"]
mod tests;
