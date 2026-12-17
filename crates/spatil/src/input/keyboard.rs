use smithay::backend::input::KeyState;
use smithay::input::keyboard::{FilterResult, Keycode, Keysym, ModifiersState, keysyms};
use smithay::utils::SERIAL_COUNTER;
use winit::event::{ElementState, KeyEvent};
use winit::platform::scancode::PhysicalKeyExtScancode;
use spatil_config::{Action, Direction, KeyCombo, SpatilConfig, keybindings::Adjust};

use crate::scene::systems;
use crate::familiar::level::LevelKind;
use crate::state::SpatilState;
use crate::state::lock_phase::{self, KeyRoute, LockedKey};

/// A keyboard nudge is one step of the equivalent drag, in that gesture's own units.
const ORBIT_STEP_PIXELS: f32 = 30.0;
const TILT_STEP_DEGREES: f32 = 5.0;

enum Handled {
    Act(Action),
    Menu(Keysym),
    CloseCard,
    CancelListening,
    TalkKeyUp,
    Input(Keysym),
    TypeInstead(String),
    Escape,
    CancelSwitch,
    PowerKey,
    ReleaseGrab,
}

/// Of Spatil's actions, what still runs while a client or input method takes the keys.
/// Switching survives an input method's grab, not a client's own inhibitor.
fn reserved_action(bound: Option<&Action>, vt: Option<i32>, switching: bool) -> Option<Action> {
    match (vt, bound) {
        (Some(vt), _) => Some(Action::ChangeVt(vt)),
        (None, Some(Action::Lock)) => Some(Action::Lock),
        (None, Some(action @ (Action::FocusNext | Action::FocusPrev))) if switching => Some(action.clone()),
        _ => None,
    }
}

fn vt_switch_target(sym: Keysym) -> Option<i32> {
    let raw = sym.raw();
    (keysyms::KEY_XF86Switch_VT_1..=keysyms::KEY_XF86Switch_VT_12)
        .contains(&raw)
        .then(|| (raw - keysyms::KEY_XF86Switch_VT_1 + 1) as i32)
}

impl SpatilState {
    pub fn handle_keyboard(&mut self, event: KeyEvent) {
        // Clients run their own repeat from the advertised repeat_info; forwarding
        // OS repeats too would double up.
        if event.repeat {
            return;
        }
        // winit gives a linux/evdev scancode; xkb keycodes are that + 8.
        let Some(scancode) = event.physical_key.to_scancode() else {
            return;
        };
        let key_state = match event.state {
            ElementState::Pressed => KeyState::Pressed,
            ElementState::Released => KeyState::Released,
        };
        self.dispatch_key(Keycode::new(scancode + 8), key_state);
    }

    pub fn dispatch_key(&mut self, keycode: Keycode, key_state: KeyState) {
        self.note_input();
        let Some(keyboard) = self.seat.get_keyboard() else {
            return;
        };
        let serial = SERIAL_COUNTER.next_serial();
        let time = self.input_time();

        // Read before `input`: the filter runs under the keyboard's lock.
        let inhibited = self.shortcuts_inhibited();
        let reserved_only = inhibited || self.ime_keyboard_grabbed();
        // A bound press is intercepted (its action returned); releases forward.
        let (filtered, mods_changed) = keyboard.input_intercept::<FilterResult<Handled>, _>(self, keycode, key_state, |data, mods, handle| {
            if key_state != KeyState::Pressed {
                // The client never saw the talk key go down, so it must not see it come up.
                if !data.session_locked() && data.is_talk_key(keycode) {
                    return FilterResult::Intercept(Handled::TalkKeyUp);
                }
                return FilterResult::Forward;
            }
            let sym = handle.modified_sym();
            // Nested with a grabbed touchpad, the way to get it back must work whatever else holds the keys.
            if data.is_grab_release_chord(mods, sym) {
                return FilterResult::Intercept(Handled::ReleaseGrab);
            }
            if let Some(route) = data.locked_key_route(mods, sym) {
                return route;
            }
            // Fixed, like the VT keys: in "menu" mode the power key never reaches a client.
            if sym.raw() == keysyms::KEY_XF86PowerOff && data.power_key_menu(&data.config) {
                return FilterResult::Intercept(Handled::PowerKey);
            }
            // Fixed, not configurable: the way out must not depend on the config being sane.
            if mods.logo && sym.raw() == keysyms::KEY_Escape && data.escapable() {
                return FilterResult::Intercept(Handled::Escape);
            }
            if data.switching() && sym.raw() == keysyms::KEY_Escape {
                return FilterResult::Intercept(Handled::CancelSwitch);
            }
            // An open menu grabs the keyboard outright, so arrow keys drive it
            // instead of reaching whichever client still holds focus underneath.
            if data.menu_is_open() {
                return FilterResult::Intercept(Handled::Menu(sym));
            }
            // A focused HUD text input takes every key, not the client underneath.
            if data.hud_input_focused() {
                return FilterResult::Intercept(Handled::Input(sym));
            }
            if reserved_only {
                return data.reserved_key_route(mods, sym, !inhibited);
            }
            if data.agent.phase() == crate::familiar::agent::AgentPhase::Listening
                && sym.raw() == keysyms::KEY_Escape
            {
                return FilterResult::Intercept(Handled::CancelListening);
            }
            // Starting to type while it listens switches to typing mode.
            if data.agent.phase() == crate::familiar::agent::AgentPhase::Listening
                && !mods.ctrl
                && !mods.alt
                && !mods.logo
                && let Some(ch) = sym.key_char().filter(|c| !c.is_control())
            {
                return FilterResult::Intercept(Handled::TypeInstead(ch.to_string()));
            }
            if data.orb_expanded() && sym.raw() == keysyms::KEY_Escape {
                return FilterResult::Intercept(Handled::CloseCard);
            }
            if let Some(vt) = vt_switch_target(sym) {
                return FilterResult::Intercept(Handled::Act(Action::ChangeVt(vt)));
            }
            let combo = key_combo(mods, sym);
            match data.keybindings.get(&combo) {
                Some(action) => FilterResult::Intercept(Handled::Act(action.clone())),
                None => FilterResult::Forward,
            }
        });
        let mods = keyboard.modifier_state();
        let handled = match filtered {
            FilterResult::Intercept(handled) => Some(handled),
            FilterResult::Forward => {
                // A switch ends on its modifier's release. Focus moves before the release is
                // forwarded, so the window left behind never sees a lone Alt tap (a menu bar
                // toggle in some apps) and the new one gets the release of a key it entered with.
                self.switch_keys_released(&mods);
                keyboard.input_forward(self, keycode, key_state, serial, time, mods_changed);
                None
            }
        };
        match handled {
            Some(Handled::Act(Action::Familiar)) => self.talk_key_down(keycode),
            Some(Handled::Act(Action::FocusNext)) => self.switch_windows(true, &mods),
            Some(Handled::Act(Action::FocusPrev)) => self.switch_windows(false, &mods),
            Some(Handled::CancelSwitch) => self.finish_switch(false),
            Some(Handled::Act(action)) => self.run_action(action),
            Some(Handled::CancelListening) => {
                self.cancel_listening();
            }
            Some(Handled::TalkKeyUp) => self.talk_key_up(),
            Some(Handled::TypeInstead(text)) => self.type_while_listening(&text),
            Some(Handled::Input(sym)) => self.hud_input_keysym(sym),
            Some(Handled::Menu(sym)) => self.menu_key(sym),
            Some(Handled::CloseCard) => self.card_escape(),
            Some(Handled::Escape) => self.escape_focused_window(),
            Some(Handled::PowerKey) => self.power_key_pressed(),
            Some(Handled::ReleaseGrab) => self.release_borrowed_grabs(),
            None => {}
        }
        self.switch_keys_released(&mods);
        // xkb's group options switch layouts inside the key itself.
        self.note_layout(true);
    }

    pub(crate) fn run_action(&mut self, action: Action) {
        match action {
            Action::Exec(cmd) => {
                if let Err(err) = crate::familiar::launch::shell_command(&cmd).spawn() {
                    tracing::warn!("failed to exec {cmd:?}: {err}");
                }
            }
            Action::Hook(spec) => self.run_hook(&spec),
            Action::CloseWindow => self.close_focused_window(),
            Action::Quit => self.should_quit = true,
            Action::ToggleScene => self.toggle_scene(),
            Action::SetScene(mode) => self.set_scene(mode),
            Action::ChangeVt(vt) => self.change_vt(vt),
            Action::Focus(direction) => self.focus_in_direction(direction),
            // Run from `dispatch_key`, which knows the modifiers that keep the switch open.
            Action::FocusNext | Action::FocusPrev => {}
            Action::MoveWindow(direction) => self.move_focused_window(direction),
            Action::Pan(direction) => self.pan_view(direction),
            Action::Present => self.toggle_present(),
            Action::Dismiss => {
                self.dismiss_modal();
            }
            Action::Fullscreen => self.toggle_fullscreen(),
            Action::Minimize => {
                if let Some(entity) = self.focused_entity() {
                    self.minimize_window(entity);
                }
            }
            Action::Zoom(adjust) => self.zoom_centered(adjust.sign()),
            Action::ResetView => self.wgpu_state.camera_controller.reset(),
            Action::Orbit(direction) => {
                let step = self.config.input.orbit_speed.to_degrees() * ORBIT_STEP_PIXELS;
                let (sx, sy) = direction.screen_step();
                self.wgpu_state.camera_controller.orbit(-sx * step, -sy * step);
            }
            Action::Tilt(adjust) => self.tilt_windows(adjust.sign() * TILT_STEP_DEGREES),
            Action::OrbCorner(corner) => self.set_orb_corner(corner),
            Action::Familiar => {}
            Action::Volume(adjust) => {
                self.volume_step(adjust == Adjust::Increase);
                self.show_level(LevelKind::Volume, None);
            }
            Action::VolumeMute => {
                self.volume_mute();
                self.show_level(LevelKind::Volume, None);
            }
            Action::MicMute => {
                self.mic_mute();
                self.show_level(LevelKind::Mic, None);
            }
            Action::Brightness(adjust) => {
                self.brightness_step(adjust == Adjust::Increase);
                self.show_level(LevelKind::Brightness, None);
            }
            Action::Media(command) => self.media_key(command),
            Action::Lock => self.lock_session(),
            Action::Layout(step) => self.step_layout(step),
            Action::Screenshot => self.request_capture(crate::capture::Kind::Screenshot),
            Action::BugBundle => self.request_capture(crate::capture::Kind::BugBundle),
        }
    }

    /// While locked every key goes to the lock surface, except a VT switch and the media keys.
    /// The client (inhibiting shortcuts) or the input method (holding the keyboard) takes
    /// every key but the ways out: locking and VT switches.
    fn reserved_key_route(&self, mods: &ModifiersState, sym: Keysym, switching: bool) -> FilterResult<Handled> {
        let bound = self.keybindings.get(&key_combo(mods, sym));
        match reserved_action(bound, vt_switch_target(sym), switching) {
            Some(action) => FilterResult::Intercept(Handled::Act(action)),
            None => FilterResult::Forward,
        }
    }

    fn locked_key_route(&self, mods: &ModifiersState, sym: Keysym) -> Option<FilterResult<Handled>> {
        let vt = vt_switch_target(sym);
        let bound = self.keybindings.get(&key_combo(mods, sym));
        let power = sym.raw() == keysyms::KEY_XF86PowerOff && self.power_key_menu(&self.config);
        let key = match (vt, bound) {
            (Some(_), _) => LockedKey::VtSwitch,
            _ if power => LockedKey::Power,
            (_, Some(Action::Volume(_) | Action::VolumeMute | Action::MicMute | Action::Brightness(_) | Action::Media(_))) => {
                LockedKey::Media
            }
            (_, Some(Action::Lock)) => LockedKey::Lock,
            _ => LockedKey::Other,
        };
        let route = match lock_phase::locked_key(self.session_lock.phase, key)? {
            KeyRoute::Forward => FilterResult::Forward,
            KeyRoute::VtSwitch => FilterResult::Intercept(Handled::Act(Action::ChangeVt(vt.unwrap_or(1)))),
            KeyRoute::Media => match bound {
                Some(action) => FilterResult::Intercept(Handled::Act(action.clone())),
                None => FilterResult::Forward,
            },
            KeyRoute::SpawnLocker => FilterResult::Intercept(Handled::Act(Action::Lock)),
            KeyRoute::Suspend => FilterResult::Intercept(Handled::PowerKey),
        };
        Some(route)
    }

    fn hud_input_keysym(&mut self, sym: Keysym) {
        use spatil_hud::widgets::InputKey;
        let key = match sym.raw() {
            keysyms::KEY_BackSpace => Some(InputKey::Backspace),
            keysyms::KEY_Delete | keysyms::KEY_KP_Delete => Some(InputKey::Delete),
            keysyms::KEY_Left | keysyms::KEY_KP_Left => Some(InputKey::Left),
            keysyms::KEY_Right | keysyms::KEY_KP_Right => Some(InputKey::Right),
            keysyms::KEY_Home | keysyms::KEY_KP_Home => Some(InputKey::Home),
            keysyms::KEY_End | keysyms::KEY_KP_End => Some(InputKey::End),
            keysyms::KEY_Return | keysyms::KEY_KP_Enter => Some(InputKey::Enter),
            keysyms::KEY_Escape => Some(InputKey::Escape),
            _ => None,
        };
        match key {
            Some(key) => self.hud_input_key(key),
            None => {
                if let Some(ch) = sym.key_char() {
                    self.hud_input_text(&ch.to_string());
                }
            }
        }
    }

    fn menu_key(&mut self, sym: Keysym) {
        match sym.raw() {
            keysyms::KEY_Escape => {
                if !self.menu_back() {
                    self.close_menu();
                }
            }
            keysyms::KEY_Up | keysyms::KEY_ISO_Left_Tab => self.menu_step(-1),
            keysyms::KEY_Down | keysyms::KEY_Tab => self.menu_step(1),
            keysyms::KEY_Left => {
                self.menu_back();
            }
            keysyms::KEY_Right => {
                if let Some(index) = self.menu_highlighted() {
                    self.menu_activate(index);
                }
            }
            keysyms::KEY_Return | keysyms::KEY_KP_Enter | keysyms::KEY_space => {
                if let Some(index) = self.menu_highlighted() {
                    self.menu_activate(index);
                }
            }
            keysyms::KEY_Home => {
                self.menu_home(false);
            }
            keysyms::KEY_End => {
                self.menu_home(true);
            }
            _ => {}
        }
    }

    fn focus_in_direction(&mut self, direction: Direction) {
        if self.world_is_modal() {
            return;
        }
        let Some(from) = self.focused_entity() else {
            return;
        };
        let Some(next) =
            systems::focus_in_direction(&self.world, &self.wgpu_state.camera, from, direction)
        else {
            return;
        };
        self.focus_entity(next);
    }

    /// the script must be executable.
    fn run_hook(&self, spec: &str) {
        let Some(hooks_dir) = SpatilConfig::config_dir().map(|d| d.join("hooks")) else {
            tracing::warn!("cannot run hook {spec:?}: no config dir");
            return;
        };
        let spawn = crate::familiar::launch::shell_command(spec)
            .current_dir(&hooks_dir)
            .spawn();
        if let Err(err) = spawn {
            tracing::warn!("failed to run hook {spec:?}: {err}");
        }
    }

    fn close_focused_window(&mut self) {
        let Some(keyboard) = self.seat.get_keyboard() else {
            return;
        };
        let Some(focused) = keyboard.current_focus() else {
            return;
        };
        if let Some(toplevel) = self.toplevels.iter().find(|t| *t.wl_surface() == focused) {
            toplevel.send_close();
        }
    }
}

fn key_combo(mods: &ModifiersState, sym: Keysym) -> KeyCombo {
    KeyCombo { ctrl: mods.ctrl, alt: mods.alt, shift: mods.shift, logo: mods.logo, sym: sym.raw() }.normalized()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shift_tab_matches_a_shift_tab_binding() {
        let combo = KeyCombo::parse("Alt+Shift+Tab").unwrap();
        let mods = ModifiersState { alt: true, shift: true, ..Default::default() };
        assert_eq!(key_combo(&mods, Keysym::from(keysyms::KEY_ISO_Left_Tab)), combo);
    }

    #[test]
    fn only_the_ways_out_survive_a_client_taking_the_keys() {
        for switching in [false, true] {
            assert!(matches!(reserved_action(Some(&Action::Lock), None, switching), Some(Action::Lock)));
            assert!(matches!(reserved_action(None, Some(3), switching), Some(Action::ChangeVt(3))));
            assert!(reserved_action(Some(&Action::Present), None, switching).is_none());
            assert!(reserved_action(Some(&Action::CloseWindow), None, switching).is_none());
            assert!(reserved_action(None, None, switching).is_none());
        }
        assert!(reserved_action(Some(&Action::FocusNext), None, false).is_none(), "an inhibiting client gets Alt+Tab");
        assert!(matches!(reserved_action(Some(&Action::FocusPrev), None, true), Some(Action::FocusPrev)));
    }

    #[test]
    fn vt_keysyms_map_to_terminals() {
        assert_eq!(vt_switch_target(Keysym::new(keysyms::KEY_XF86Switch_VT_1)), Some(1));
        assert_eq!(vt_switch_target(Keysym::new(keysyms::KEY_XF86Switch_VT_12)), Some(12));
        // Plain F1 is not a VT switch: the keymap only yields XF86Switch_VT_n with Ctrl+Alt.
        assert_eq!(vt_switch_target(Keysym::new(keysyms::KEY_F1)), None);
        assert_eq!(vt_switch_target(Keysym::new(keysyms::KEY_a)), None);
    }
}
