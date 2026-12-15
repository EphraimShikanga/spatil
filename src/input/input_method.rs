//! Input methods: text-input v3, input-method v2 and virtual keyboards.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use smithay::reexports::wayland_server::DisplayHandle;
use smithay::reexports::wayland_server::Resource;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{Logical, Rectangle};
use smithay::wayland::input_method::{InputMethodHandler, InputMethodManagerState, InputMethodSeat, PopupSurface};
use smithay::wayland::text_input::{TextInputManagerState, TextInputSeat};
use smithay::wayland::virtual_keyboard::VirtualKeyboardManagerState;
use smithay::{delegate_input_method_manager, delegate_text_input_manager, delegate_virtual_keyboard_manager};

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

impl SpatilState {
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
