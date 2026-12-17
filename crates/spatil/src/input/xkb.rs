//! The xkb keymap from `[keyboard]`, Num Lock, and the active layout shown through Level.

use smithay::input::keyboard::{xkb, KeyboardHandle, KeyboardTarget, Keycode, XkbConfig};
use smithay::input::Seat;
use smithay::utils::SERIAL_COUNTER;
use spatil_config::{Keyboard, keybindings::LayoutStep};

use crate::familiar::level::LevelKind;
use crate::state::SpatilState;

const CAPS_LOCK_KEYCODE: u32 = 66;

/// Empty fields fall back to xkbcommon's defaults (the `XKB_DEFAULT_*` variables).
fn xkb_config(keyboard: &Keyboard) -> XkbConfig<'_> {
    XkbConfig {
        rules: keyboard.xkb_rules.trim(),
        model: keyboard.xkb_model.trim(),
        layout: keyboard.xkb_layout.trim(),
        variant: keyboard.xkb_variant.trim(),
        options: Some(keyboard.xkb_options.trim()).filter(|o| !o.is_empty()).map(str::to_string),
    }
}

/// A keymap xkb cannot build is reported and replaced by xkb's defaults, so a typo in the
/// config never stops Spatil from starting.
pub fn add_keyboard(seat: &mut Seat<SpatilState>, config: &Keyboard) -> KeyboardHandle<SpatilState> {
    match seat.add_keyboard(xkb_config(config), config.repeat_delay, config.repeat_rate) {
        Ok(keyboard) => keyboard,
        Err(err) => {
            tracing::warn!(
                "[keyboard] xkb_layout = {:?}, xkb_variant = {:?}, xkb_options = {:?}: xkb could not build this keymap ({err:?}); using xkb's defaults",
                config.xkb_layout,
                config.xkb_variant,
                config.xkb_options
            );
            seat.add_keyboard(Default::default(), config.repeat_delay, config.repeat_rate)
                .expect("xkb could not build its default keymap")
        }
    }
}

impl SpatilState {
    /// Startup: Num Lock, and the first layout taken as already seen.
    pub fn init_keyboard(&mut self) {
        if self.config.keyboard.numlock {
            self.lock_numlock();
        }
        self.note_layout(false);
    }

    /// Reload: a new keymap only when a keymap field changed, so an unrelated save keeps the
    /// active layout; smithay replays held keys into the new state.
    pub fn reload_keyboard(&mut self, old: &Keyboard, new: &Keyboard) {
        let Some(keyboard) = self.seat.get_keyboard() else {
            return;
        };
        keyboard.change_repeat_info(new.repeat_rate, new.repeat_delay);
        if !old.keymap_changed(new) {
            return;
        }
        if let Err(err) = keyboard.set_xkb_config(self, xkb_config(new)) {
            tracing::warn!(
                "[keyboard] xkb_layout = {:?}, xkb_variant = {:?}, xkb_options = {:?}: xkb could not build this keymap ({err:?}); keeping the old one",
                new.xkb_layout,
                new.xkb_variant,
                new.xkb_options
            );
            return;
        }
        if new.numlock {
            self.lock_numlock();
        }
        self.note_layout(false);
    }

    /// Only right after a keymap is built: smithay's `set_modifier_state` resets the layout
    /// to the first, which a fresh keymap is already on.
    fn lock_numlock(&mut self) {
        let Some(keyboard) = self.seat.get_keyboard() else {
            return;
        };
        let mut mods = keyboard.modifier_state();
        if mods.num_lock {
            return;
        }
        mods.num_lock = true;
        if keyboard.set_modifier_state(mods) == 0 {
            return;
        }
        // set_modifier_state tells no client, so the focused one hears it here.
        if let Some(focus) = keyboard.current_focus() {
            let mods = keyboard.modifier_state();
            let seat = self.seat.clone();
            KeyboardTarget::modifiers(&focus, &seat, self, mods, SERIAL_COUNTER.next_serial());
        }
    }

    pub fn step_layout(&mut self, step: LayoutStep) {
        let Some(keyboard) = self.seat.get_keyboard() else {
            return;
        };
        keyboard.with_xkb_state(self, |mut ctx| match step {
            LayoutStep::Next => ctx.cycle_next_layout(),
            LayoutStep::Prev => ctx.cycle_prev_layout(),
        });
        self.note_layout(true);
    }

    /// Records the effective layout; a change shows Level when `show` is set.
    pub fn note_layout(&mut self, show: bool) {
        let Some(keyboard) = self.seat.get_keyboard() else {
            return;
        };
        let layout = keyboard.modifier_state().serialized.layout_effective;
        if self.keyboard_layout == Some(layout) {
            return;
        }
        let first = self.keyboard_layout.is_none();
        self.keyboard_layout = Some(layout);
        if show && !first {
            self.show_level(LevelKind::Layout, None);
        }
    }

    pub fn keyboard_layout_command(&mut self, text: &str) -> bool {
        let step = match text.trim() {
            "next" => LayoutStep::Next,
            "prev" | "previous" => LayoutStep::Prev,
            _ => return false,
        };
        self.step_layout(step);
        true
    }

    pub fn keyboard_report(&mut self) -> serde_json::Value {
        let Some(keyboard) = self.seat.get_keyboard() else {
            return serde_json::json!({});
        };
        let mods = keyboard.modifier_state();
        let (index, name, layouts, caps_key) = keyboard.with_xkb_state(self, |ctx| {
            let xkb = ctx.xkb().lock().unwrap();
            let layout = xkb.active_layout();
            let syms = xkb.raw_syms_for_key_in_layout(Keycode::new(CAPS_LOCK_KEYCODE), layout);
            let caps_key = syms.first().map(|sym| xkb::keysym_get_name(*sym)).unwrap_or_default();
            (layout.0, xkb.layout_name(layout).to_string(), xkb.layouts().count(), caps_key)
        });
        let (_, code) = self.current_layout();
        serde_json::json!({
            "layout": index,
            "layout_name": name,
            "layout_code": code,
            "layouts": layouts,
            "num_lock": mods.num_lock,
            "caps_lock": mods.caps_lock,
            "caps_key": caps_key,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_xkb_fields_are_left_to_xkbcommon() {
        let keyboard = Keyboard {
            xkb_rules: "evdev".into(),
            xkb_layout: "us,fr".into(),
            xkb_variant: ",azerty".into(),
            xkb_options: "ctrl:nocaps,grp:alt_shift_toggle".into(),
            ..Default::default()
        };
        let xkb = xkb_config(&keyboard);
        assert_eq!((xkb.rules, xkb.model, xkb.layout, xkb.variant), ("evdev", "pc105", "us,fr", ",azerty"));
        assert_eq!(xkb.options.as_deref(), Some("ctrl:nocaps,grp:alt_shift_toggle"));
        assert_eq!(xkb_config(&Keyboard::default()).options, None);
    }
}
