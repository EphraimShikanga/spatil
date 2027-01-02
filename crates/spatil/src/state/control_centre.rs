//! The control centre by keys: what opens it, which keys are its own, and keys held down in it.

use std::time::{Duration, Instant};

use smithay::input::keyboard::{Keysym, ModifiersState, keysyms};
use spatil_shell::keys::PanelKey;

use super::SpatilState;
use super::drawer::Repeat;
use crate::redraw::Next;

#[derive(Default)]
pub struct ControlCentreKeys {
    repeat: Option<Repeat>,
}

/// What a key does in a panel. With Ctrl, Alt or Super it is a shortcut, bound or not.
pub(crate) fn panel_key(sym: Keysym, mods: &ModifiersState) -> Option<PanelKey> {
    if mods.ctrl || mods.alt || mods.logo {
        return None;
    }
    Some(match sym.raw() {
        keysyms::KEY_ISO_Left_Tab => PanelKey::Previous,
        keysyms::KEY_Tab if mods.shift => PanelKey::Previous,
        keysyms::KEY_Tab => PanelKey::Next,
        keysyms::KEY_Left | keysyms::KEY_KP_Left => PanelKey::Left,
        keysyms::KEY_Right | keysyms::KEY_KP_Right => PanelKey::Right,
        keysyms::KEY_Up | keysyms::KEY_KP_Up => PanelKey::Up,
        keysyms::KEY_Down | keysyms::KEY_KP_Down => PanelKey::Down,
        keysyms::KEY_Return | keysyms::KEY_KP_Enter | keysyms::KEY_space => PanelKey::Press,
        keysyms::KEY_Delete | keysyms::KEY_KP_Delete => PanelKey::Delete,
        keysyms::KEY_Menu => PanelKey::Menu,
        keysyms::KEY_F10 if mods.shift => PanelKey::Menu,
        _ => return None,
    })
}

/// A key that leaves the field it is typed in, where the others edit the text.
pub(crate) fn leaves_a_field(sym: Keysym) -> bool {
    matches!(
        sym.raw(),
        keysyms::KEY_Tab | keysyms::KEY_ISO_Left_Tab | keysyms::KEY_Up | keysyms::KEY_KP_Up | keysyms::KEY_Down | keysyms::KEY_KP_Down
    )
}

/// Held down, these do it again; what presses, closes or types a letter does not.
fn repeats(sym: Keysym) -> bool {
    leaves_a_field(sym)
        || matches!(
            sym.raw(),
            keysyms::KEY_Left | keysyms::KEY_KP_Left | keysyms::KEY_Right | keysyms::KEY_KP_Right | keysyms::KEY_BackSpace
        )
}

impl SpatilState {
    /// Opens it with the keys in it, and closes it again. Opened with the mouse, it takes the keys first.
    pub(crate) fn toggle_control_centre(&mut self) {
        if self.shell.panel_has_keys() {
            return self.shell_do(|f| {
                f.close_menu();
                f.close_orb();
            });
        }
        if !self.shell.params.enabled || self.session_locked() || self.shell.password.is_open() || !self.may_tap() {
            return;
        }
        if self.shell.drawer.out() {
            self.shell_do(|f| f.close_drawer());
            return self.open_card_when_home();
        }
        self.shell_do(|f| {
            if !f.orb_expanded() {
                f.open_orb();
            }
            f.take_keys();
        });
        self.magnifier_typed();
    }

    /// A key for the panel, or for the field in it.
    pub(crate) fn panel_keysym(&mut self, code: u32, sym: Keysym, mods: ModifiersState) {
        if sym.is_modifier_key() {
            return;
        }
        let delay = Duration::from_millis(self.config.keyboard.repeat_delay.max(1) as u64);
        let again = repeats(sym) && self.config.keyboard.repeat_rate > 0;
        self.control_centre.repeat = again.then(|| Repeat { code, sym, mods, next: Instant::now() + delay });
        self.press_in_panel(sym, &mods);
    }

    pub(crate) fn panel_key_up(&mut self, code: u32) {
        self.control_centre.repeat.take_if(|repeat| repeat.code == code);
    }

    fn press_in_panel(&mut self, sym: Keysym, mods: &ModifiersState) {
        if self.shell.hud_input_focused() && !leaves_a_field(sym) {
            self.hud_input_keysym(sym);
        } else if let Some(key) = panel_key(sym, mods) {
            self.shell_do(|f| f.panel_key(key));
        }
    }

    /// Every frame: the key that is held down.
    pub(crate) fn tick_control_centre(&mut self) -> Next {
        if !self.shell.panel_has_keys() || self.shell.menu_is_open() {
            self.control_centre.repeat = None;
        }
        if let Some(repeat) = self.control_centre.repeat.as_mut().filter(|repeat| repeat.next <= Instant::now()) {
            repeat.next = Instant::now() + Duration::from_secs(1) / self.config.keyboard.repeat_rate.max(1) as u32;
            let (sym, mods) = (repeat.sym, repeat.mods);
            self.press_in_panel(sym, &mods);
        }
        Next::at(self.control_centre.repeat.as_ref().map(|repeat| repeat.next))
    }
}

#[cfg(test)]
#[path = "../tests/state/control_centre.rs"]
mod tests;
