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

    /// Takes the feedback of the surfaces this frame draws and discards the others'.
    pub fn take_frame_feedback(&mut self) -> Vec<PresentationFeedbackCallback> {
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

    pub fn frame_refresh(&self) -> Refresh {
        refresh_period(self.output_info.current.refresh)
    }

    /// A vblank put the frame on screen (DRM): its hardware time and sequence.
    pub fn frame_presented(&mut self, time: Option<Duration>, sequence: u32) {
        let feedback = std::mem::take(&mut self.presentation_in_flight);
        if feedback.is_empty() {
            return;
        }
        let (time, flags) = match time {
            Some(time) => (time, Kind::Vsync | Kind::HwClock | Kind::HwCompletion),
            None => (Duration::from(Clock::<Monotonic>::new().now()), Kind::Vsync | Kind::HwCompletion),
        };
        let refresh = self.frame_refresh();
        for callback in feedback {
            callback.presented(&self.output, time, refresh, sequence as u64, flags);
        }
    }

    /// The nested frame was handed to the host: no vblank, so the time it was submitted.
    pub fn frame_submitted(&mut self, feedback: Vec<PresentationFeedbackCallback>) {
        let now = Duration::from(Clock::<Monotonic>::new().now());
        let refresh = self.frame_refresh();
        for callback in feedback {
            callback.presented(&self.output, now, refresh, 0, Kind::empty());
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
mod tests {
    use super::*;

    #[test]
    fn the_refresh_is_the_mode_period() {
        assert_eq!(refresh_period(60_000), Refresh::Fixed(Duration::from_nanos(16_666_666)));
        assert_eq!(refresh_period(144_000), Refresh::Fixed(Duration::from_nanos(6_944_444)));
        assert_eq!(refresh_period(0), Refresh::Unknown);
    }
}
