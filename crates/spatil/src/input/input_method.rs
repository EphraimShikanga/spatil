//! Input methods: text-input v3, input-method v2 and virtual keyboards.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use smithay::reexports::wayland_server::DisplayHandle;
use smithay::reexports::wayland_server::Resource;
use smithay::reexports::wayland_server::backend::ObjectId;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{Logical, Point, Rectangle};
use smithay::wayland::input_method::{InputMethodHandler, InputMethodManagerState, InputMethodSeat, PopupSurface};
use smithay::wayland::text_input::{TextInputManagerState, TextInputSeat};
use smithay::wayland::virtual_keyboard::VirtualKeyboardManagerState;
use smithay::{delegate_input_method_manager, delegate_text_input_manager, delegate_virtual_keyboard_manager};

use crate::handlers::compositor::tree_contains;
use crate::renderer::SurfaceQuad;
use crate::scene::components::WaylandSurface;
use crate::state::SpatilState;

pub struct InputMethodStates {
    pub text_input: TextInputManagerState,
    pub input_method: InputMethodManagerState,
    pub virtual_keyboard: VirtualKeyboardManagerState,
    /// Set while the session is locked: no new virtual keyboard may bind.
    pub virtual_keyboards_blocked: Arc<AtomicBool>,
    /// The input method's candidate window, if it has one.
    pub popup: Option<PopupSurface>,
    /// Familiar's HUD input has the keys, so the client's text input is left.
    pub text_input_suppressed: bool,
}

impl InputMethodStates {
    pub fn new(dh: &DisplayHandle) -> Self {
        let blocked = Arc::new(AtomicBool::new(false));
        let filter = blocked.clone();
        Self {
            text_input: TextInputManagerState::new::<SpatilState>(dh),
            input_method: InputMethodManagerState::new::<SpatilState, _>(dh, |_| true),
            virtual_keyboard: VirtualKeyboardManagerState::new::<SpatilState, _>(dh, move |_| {
                !filter.load(Ordering::Relaxed)
            }),
            virtual_keyboards_blocked: blocked,
            popup: None,
            text_input_suppressed: false,
        }
    }
}

/// The candidate window's top-left: under the caret, or above it if there is no room below,
/// kept on screen. `caret` is the caret's screen bounding box `[x, y, w, h]`.
pub fn place_ime_popup(caret: [f32; 4], popup: (f32, f32), screen: (f32, f32)) -> (f32, f32) {
    let [x, y, _, h] = caret;
    let below = y + h;
    let top = if below + popup.1 > screen.1 && y - popup.1 >= 0.0 { y - popup.1 } else { below };
    let clamp = |v: f32, size: f32, extent: f32| v.min(extent - size).max(0.0);
    (clamp(x, popup.0, screen.0), clamp(top, popup.1, screen.1))
}

/// The screen bounding box `[x, y, w, h]` of projected points.
pub fn bounding_box(corners: &[Point<f64, Logical>]) -> Option<[f32; 4]> {
    let first = corners.first()?;
    let (mut x0, mut y0, mut x1, mut y1) = (first.x, first.y, first.x, first.y);
    for p in corners {
        (x0, y0, x1, y1) = (x0.min(p.x), y0.min(p.y), x1.max(p.x), y1.max(p.y));
    }
    Some([x0 as f32, y0 as f32, (x1 - x0) as f32, (y1 - y0) as f32])
}

impl SpatilState {
    /// The input method's candidate window, for commits, frame callbacks and the HUD.
    pub fn ime_popup_surface(&self) -> Option<WlSurface> {
        self.ime.popup.as_ref().filter(|p| p.alive()).map(|p| p.wl_surface().clone())
    }

    pub fn ime_commit_target(&self, surface: &WlSurface) -> Option<ObjectId> {
        let popup = self.ime_popup_surface()?;
        tree_contains(&popup, surface).then(|| popup.id())
    }

    // A sunk family, or the world under the lock, hides its candidates too.
    fn ime_parent_shown(&self, parent: &WlSurface) -> bool {
        if self.session_locked() {
            return self.lock_surfaces().contains(parent);
        }
        let root = self.root_surface(parent).id();
        let found = self.world.query::<&WaylandSurface>().iter().find(|(_, s)| s.id == root).map(|(e, s)| (e, s.visible && !s.closing));
        match found {
            Some((entity, shown)) => shown && !self.is_minimized(self.family_root(entity)),
            None => true,
        }
    }

    /// Where the candidate window goes this frame, in screen pixels `[x, y, w, h]`.
    pub fn ime_popup_rect(&self) -> Option<[f32; 4]> {
        let popup = self.ime.popup.as_ref().filter(|p| p.alive())?;
        let parent = popup.get_parent()?.surface.clone();
        let mut active = false;
        self.seat.text_input().with_active_text_input(|_, surface| active |= *surface == parent);
        if !active || !self.ime_parent_shown(&parent) {
            return None;
        }
        let id = popup.wl_surface().id();
        let (_, SurfaceQuad { quad, .. }) = self.wgpu_state.quads.iter().find(|(q, _)| *q == id)?;
        let caret = popup.text_input_rectangle();
        let (x, y) = (caret.loc.x as f64, caret.loc.y as f64);
        let (w, h) = (caret.size.w as f64, caret.size.h as f64);
        let corners: Vec<Point<f64, Logical>> = [(x, y), (x + w, y), (x, y + h), (x + w, y + h)]
            .into_iter()
            .filter_map(|corner| self.surface_to_screen_point(&parent, corner.into()))
            .collect();
        let caret = bounding_box(&corners)?;
        let size = (quad.width as f32, quad.height as f32);
        let screen = (self.wgpu_state.width.max(1) as f32, self.wgpu_state.height.max(1) as f32);
        let (left, top) = place_ime_popup(caret, size, screen);
        Some([left, top, size.0, size.1])
    }

    /// An input method holds the keyboard: keys reach it before Spatil's bindings.
    pub fn ime_keyboard_grabbed(&self) -> bool {
        self.seat.get_keyboard().is_some_and(|k| k.is_grabbed()) && self.seat.input_method().keyboard_grabbed()
    }

    /// Once per tick: the lock outranks the input method, and Familiar's HUD inputs keep it
    /// off the client underneath.
    pub fn sync_input_method(&mut self) {
        let locked = self.session_locked();
        self.ime.virtual_keyboards_blocked.store(locked, Ordering::Relaxed);
        if locked
            && self.ime_keyboard_grabbed()
            && let Some(keyboard) = self.seat.get_keyboard()
        {
            keyboard.unset_grab(self);
        }

        let text_input = self.seat.text_input().clone();
        if self.hud_input_focused() {
            if !self.ime.text_input_suppressed || text_input.focus().is_some() {
                text_input.leave();
                text_input.set_focus(None);
                self.ime.text_input_suppressed = true;
            }
        } else if self.ime.text_input_suppressed {
            self.ime.text_input_suppressed = false;
            let focus = self.seat.get_keyboard().and_then(|k| k.current_focus());
            let has_focus = focus.is_some();
            text_input.set_focus(focus);
            if has_focus {
                text_input.enter();
            }
        }
    }
}

impl InputMethodHandler for SpatilState {
    fn new_popup(&mut self, surface: PopupSurface) {
        self.ime.popup = Some(surface);
    }

    fn dismiss_popup(&mut self, surface: PopupSurface) {
        if self.ime.popup.as_ref() == Some(&surface) {
            self.ime.popup = None;
        }
    }

    fn popup_repositioned(&mut self, _surface: PopupSurface) {}

    // Spatil places the popup from the caret itself; the parent's own rectangle is enough.
    fn parent_geometry(&self, parent: &WlSurface) -> Rectangle<i32, Logical> {
        let id = parent.id();
        self.world
            .query::<&WaylandSurface>()
            .iter()
            .find(|(_, s)| s.id == id)
            .map(|(_, s)| Rectangle::from_size((s.size.0 as i32, s.size.1 as i32).into()))
            .unwrap_or_default()
    }
}

delegate_text_input_manager!(SpatilState);
delegate_input_method_manager!(SpatilState);
delegate_virtual_keyboard_manager!(SpatilState);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::constraints::surface_to_screen;
    use cgmath::{Deg, Matrix4, Point3, Quaternion, Rotation3, Vector3};

    const SCREEN: (f32, f32) = (1920.0, 1080.0);
    const POPUP: (f32, f32) = (300.0, 120.0);

    #[test]
    fn the_candidates_open_under_the_caret() {
        assert_eq!(place_ime_popup([500.0, 400.0, 2.0, 20.0], POPUP, SCREEN), (500.0, 420.0));
    }

    #[test]
    fn at_the_bottom_edge_they_flip_above() {
        assert_eq!(place_ime_popup([500.0, 1000.0, 2.0, 20.0], POPUP, SCREEN), (500.0, 880.0));
        // No room either way: stay below, pulled back onto the screen.
        assert_eq!(place_ime_popup([500.0, 60.0, 2.0, 1000.0], POPUP, SCREEN), (500.0, 960.0));
    }

    #[test]
    fn at_the_side_edges_they_slide_back_on() {
        assert_eq!(place_ime_popup([1800.0, 400.0, 2.0, 20.0], POPUP, SCREEN), (1620.0, 420.0));
        assert_eq!(place_ime_popup([-40.0, 400.0, 2.0, 20.0], POPUP, SCREEN).0, 0.0);
    }

    fn projected_caret(model: Matrix4<f32>, vp: Matrix4<f32>, y: f64) -> [f32; 4] {
        let screen = (SCREEN.0 as f64, SCREEN.1 as f64);
        let corners: Vec<Point<f64, Logical>> = [(100.0, y), (102.0, y), (100.0, y + 20.0), (102.0, y + 20.0)]
            .into_iter()
            .map(|c| surface_to_screen(model, vp, (800.0, 600.0), screen, c.into()).unwrap())
            .collect();
        bounding_box(&corners).unwrap()
    }

    #[test]
    fn a_reclined_windows_caret_keeps_the_candidates_clear_of_it() {
        let view = Matrix4::look_at_rh(Point3::new(0.0, 1.2, 2.5), Point3::new(0.0, 0.0, 0.0), Vector3::unit_y());
        let vp = cgmath::perspective(Deg(45.0), 16.0 / 9.0, 0.1, 100.0) * view;
        let model = Matrix4::from(Quaternion::from_angle_x(Deg(-45.0))) * Matrix4::from_nonuniform_scale(0.8, 0.6, 1.0);
        let far = projected_caret(model, vp, 200.0);
        let (left, top) = place_ime_popup(far, POPUP, SCREEN);
        assert!(top >= far[1] + far[3] - 1e-3, "{top} must clear the caret {far:?}");
        assert!((left - far[0]).abs() < 1e-3);
        // The lower edge of a reclined window is nearer the camera, so its caret is taller.
        let near = projected_caret(model, vp, 560.0);
        assert!(near[3] > far[3], "{near:?} vs {far:?}");
    }
}
