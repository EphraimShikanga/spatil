//! Keyboard shortcuts inhibitors, and Super+Escape, which overrides them and pointer constraints.

use smithay::delegate_keyboard_shortcuts_inhibit;
use smithay::reexports::wayland_server::Resource;
use smithay::reexports::wayland_server::backend::ObjectId;
use smithay::wayland::keyboard_shortcuts_inhibit::{
    KeyboardShortcutsInhibitHandler, KeyboardShortcutsInhibitState, KeyboardShortcutsInhibitor,
};

use crate::state::SpatilState;

impl SpatilState {
    /// The keyboard-focused window's inhibitor holds, unless the session is locked or the
    /// window was let go with Super+Escape.
    pub fn refresh_shortcuts_inhibitors(&mut self) {
        self.shortcuts_inhibitors.retain(|i| i.wl_surface().is_alive());
        let focused = self.wgpu_state.focused_surface.clone();
        let allowed = !self.session_locked() && focused.is_some() && self.escaped != focused;
        for inhibitor in self.shortcuts_inhibitors.clone() {
            let wanted = allowed && Some(self.root_surface(inhibitor.wl_surface()).id()) == focused;
            if wanted != inhibitor.is_active() {
                if wanted {
                    inhibitor.activate();
                } else {
                    inhibitor.inactivate();
                }
            }
        }
    }

    pub fn shortcuts_inhibited(&self) -> bool {
        self.shortcuts_inhibitors.iter().any(|i| i.is_active())
    }

    /// Whether Super+Escape has anything to let go of.
    pub fn escapable(&self) -> bool {
        self.pointer_constraint.is_some() || self.shortcuts_inhibited()
    }

    /// Super+Escape: the focused window lets go of the pointer and the keyboard shortcuts
    /// until it is focused again.
    pub fn escape_focused_window(&mut self) {
        self.escaped = self.wgpu_state.focused_surface.clone();
        self.release_pointer_constraint();
        self.refresh_shortcuts_inhibitors();
    }

    /// Leaving the escaped window, and coming back, lets it constrain and inhibit again.
    pub fn escape_focus_moved(&mut self, root: Option<&ObjectId>) {
        if self.escaped.as_ref() != root {
            self.escaped = None;
        }
    }
}

impl KeyboardShortcutsInhibitHandler for SpatilState {
    fn keyboard_shortcuts_inhibit_state(&mut self) -> &mut KeyboardShortcutsInhibitState {
        &mut self.keyboard_shortcuts_inhibit_state
    }

    fn new_inhibitor(&mut self, inhibitor: KeyboardShortcutsInhibitor) {
        self.shortcuts_inhibitors.push(inhibitor);
        self.refresh_shortcuts_inhibitors();
    }

    fn inhibitor_destroyed(&mut self, inhibitor: KeyboardShortcutsInhibitor) {
        self.shortcuts_inhibitors.retain(|i| *i != inhibitor);
    }
}

delegate_keyboard_shortcuts_inhibit!(SpatilState);
