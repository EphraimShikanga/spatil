//! wp_presentation: telling clients when, and whether, their frames reached the screen.

use std::time::Duration;

use smithay::reexports::wayland_protocols::wp::presentation_time::server::wp_presentation_feedback::Kind;
use smithay::utils::IsAlive;
use smithay::reexports::wayland_server::Resource;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::desktop::PopupManager;
use smithay::utils::{Clock, Monotonic};
use smithay::wayland::compositor::{TraversalAction, with_surface_tree_downward};
use smithay::wayland::presentation::{PresentationFeedbackCachedState, PresentationFeedbackCallback, Refresh};

use crate::scene::components::WaylandSurface;
use crate::state::SpatilState;

/// The mode's frame period, for `Refresh::Fixed`.
pub fn refresh_period(refresh_mhz: i32) -> Refresh {
    match refresh_mhz {
        r if r > 0 => Refresh::fixed(Duration::from_nanos(1_000_000_000_000 / r as u64)),
        _ => Refresh::Unknown,
    }
}

fn drain_tree(root: &WlSurface, mut f: impl FnMut(PresentationFeedbackCallback)) {
    with_surface_tree_downward(
        root,
        (),
        |_, _, _| TraversalAction::DoChildren(()),
        |_, states, _| {
            let mut cached = states.cached_state.get::<PresentationFeedbackCachedState>();
            for callback in cached.current().callbacks.drain(..) {
                f(callback);
            }
        },
        |_, _, _| true,
    );
}

impl SpatilState {
    /// Every surface that could carry feedback, and whether this frame draws it.
    fn feedback_surfaces(&self) -> Vec<(WlSurface, bool)> {
        let locked = self.session_locked();
        let mut surfaces = Vec::new();
        for toplevel in &self.toplevels {
            let root = toplevel.wl_surface();
            let shown = !locked
                && self
                    .world
                    .query::<&WaylandSurface>()
                    .iter()
                    .any(|(_, s)| &s.surface == root && s.visible && !s.closing);
            surfaces.push((root.clone(), shown));
            for (popup, _) in PopupManager::popups_for_surface(root) {
                surfaces.push((popup.wl_surface().clone(), shown));
            }
        }
        surfaces.extend(self.layer_surfaces().into_iter().map(|s| (s, !locked)));
        surfaces.extend(self.lock_surfaces().into_iter().map(|s| (s, locked)));
        if let Some(cursor) = self.client_cursor_surface() {
            surfaces.push((cursor, true));
        }
        if let Some(popup) = self.ime_popup_surface() {
            let shown = self.wgpu_state.hud_layout.iter().any(|q| q.id == popup.id());
            surfaces.push((popup, shown));
        }
        surfaces
    }

    /// Takes the feedback of the surfaces output `index`'s frame draws and discards the others'.
    pub fn take_frame_feedback(&mut self, _index: usize) -> Vec<PresentationFeedbackCallback> {
        let mut taken = Vec::new();
        for (surface, shown) in self.feedback_surfaces() {
            if !surface.alive() {
                continue;
            }
            drain_tree(&surface, |callback| match shown {
                true => taken.push(callback),
                false => callback.discarded(),
            });
        }
        taken
    }

    pub fn frame_refresh(&self, index: usize) -> Refresh {
        self.outputs.get(index).map_or(Refresh::Unknown, |o| refresh_period(o.info.current.refresh))
    }

    /// A vblank put the frame on screen (DRM): its hardware time and sequence.
    pub fn frame_presented(&mut self, index: usize, time: Option<Duration>, sequence: u32) {
        let Some(slot) = self.outputs.get_mut(index) else {
            return;
        };
        let feedback = std::mem::take(&mut slot.presentation_in_flight);
        if feedback.is_empty() {
            return;
        }
        let (output, straight) = (slot.output.clone(), slot.straight.on.is_straight());
        let (time, flags) = match time {
            Some(time) => (time, Kind::Vsync | Kind::HwClock | Kind::HwCompletion),
            None => (Duration::from(Clock::<Monotonic>::new().now()), Kind::Vsync | Kind::HwCompletion),
        };
        let flags = if straight { flags | Kind::ZeroCopy } else { flags };
        let refresh = self.frame_refresh(index);
        for callback in feedback {
            callback.presented(&output, time, refresh, sequence as u64, flags);
        }
    }

    /// The nested frame was handed to the host: no vblank, so the time it was submitted.
    pub fn frame_submitted(&mut self, index: usize, feedback: Vec<PresentationFeedbackCallback>) {
        let Some((output, straight)) = self.outputs.get(index).map(|o| (o.output.clone(), o.straight.on.is_straight())) else {
            return self.frame_dropped(feedback);
        };
        let now = Duration::from(Clock::<Monotonic>::new().now());
        let refresh = self.frame_refresh(index);
        for callback in feedback {
            callback.presented(&output, now, refresh, 0, if straight { Kind::ZeroCopy } else { Kind::empty() });
        }
    }

    /// The flip did not happen: nothing the frame drew was shown.
    pub fn frame_dropped(&mut self, feedback: Vec<PresentationFeedbackCallback>) {
        for callback in feedback {
            callback.discarded();
        }
    }
}

#[cfg(test)]
#[path = "../tests/state/presentation_time.rs"]
mod tests;
