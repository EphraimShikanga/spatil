use std::collections::HashSet;
use std::time::Duration;

use smithay::backend::input::KeyState;
use smithay::input::keyboard::{FilterResult, Keycode, KeyboardTarget, Keysym, ModifiersState, keysyms};
use smithay::utils::SERIAL_COUNTER;
use winit::event::{ElementState, KeyEvent};
use winit::platform::scancode::PhysicalKeyExtScancode;
use spatil_config::{Action, KeyCombo, SpatilConfig, keybindings::Adjust};

use crate::shell::level::LevelKind;
use crate::input::travel::walks;
use crate::state::SpatilState;
use crate::state::control_centre::{leaves_a_field, panel_key};
use crate::state::drawer::leaves_the_drawer_open;
use crate::state::frozen::FrozenKey;
use crate::state::password::works_meanwhile;
use crate::state::lock_phase::{self, KeyRoute, LockedKey};

/// One `look` key's turn, in radians.
const LOOK_STEP: f32 = 10.0 * std::f32::consts::PI / 180.0;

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
    TileCandidate,
    PutBack,
    StopWaiting,
    Rename(Keysym),
    Unheard,
    PowerKey,
    ReleaseGrab,
    Walk,
    Drawer(Keysym, ModifiersState),
    Password(Keysym, ModifiersState),
    Closing(Keysym, ModifiersState),
    Choosing(Keysym, ModifiersState),
    Frozen(FrozenKey),
    Panel(Keysym, ModifiersState),
    /// The drawer closes for this, and so does a control centre that has the keys.
    Instead(Action),
}

/// Which held keys Spatil kept to itself: an app that didn't hear a key go down must not hear it
/// come up, since a release names the key as well as a press does.
#[derive(Debug, Default)]
pub struct KeptKeys {
    down: HashSet<u32>,
    /// A kept key changed the modifiers, and the app hasn't been told.
    modifiers_due: bool,
}

impl KeptKeys {
    fn pressed(&mut self, code: u32, kept: bool) {
        if kept {
            self.down.insert(code);
        } else {
            self.down.remove(&code);
        }
    }

    /// Whether the press of the key now coming up was kept.
    fn released(&mut self, code: u32) -> bool {
        self.down.remove(&code)
    }
}

/// Of Spatil's actions, what still runs while a client or input method takes the keys.
/// Switching survives an input method's grab, not a client's own inhibitor.
fn reserved_action(bound: Option<&Action>, vt: Option<i32>, switching: bool) -> Option<Action> {
    match (vt, bound) {
        (Some(vt), _) => Some(Action::ChangeVt(vt)),
        (None, Some(action @ (Action::Lock | Action::StopSharing | Action::Record))) => Some(action.clone()),
        (None, Some(action @ (Action::FocusNext | Action::FocusPrev | Action::NextVillage | Action::PrevVillage))) if switching => Some(action.clone()),
        _ => None,
    }
}

fn works_while_choosing(action: &Action) -> bool {
    matches!(
        action,
        Action::Volume(_)
            | Action::VolumeMute
            | Action::MicMute
            | Action::Brightness(_)
            | Action::Media(_)
            | Action::Lock
            | Action::ScreenOff
            | Action::BugBundle
            | Action::StopSharing
            | Action::Record
    )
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

    /// Nested: lets go of the modifiers the host no longer holds.
    pub fn follow_host_modifiers(&mut self, host: winit::keyboard::ModifiersState) {
        self.wake("a key");
        // This comes with every key, before it or after it. If the key's own release still comes, it was a tap.
        let tap = std::mem::take(&mut self.tap);
        self.release_keys(|sym| match sym.raw() {
            keysyms::KEY_Super_L | keysyms::KEY_Super_R => !host.super_key(),
            keysyms::KEY_Control_L | keysyms::KEY_Control_R => !host.control_key(),
            keysyms::KEY_Alt_L | keysyms::KEY_Alt_R => !host.alt_key(),
            keysyms::KEY_Shift_L | keysyms::KEY_Shift_R => !host.shift_key(),
            _ => false,
        });
        self.tap = tap;
    }

    /// Lets go of the held keys whose symbol passes `lost`.
    pub fn release_keys(&mut self, lost: impl Fn(Keysym) -> bool) {
        self.wake("a key");
        // Nobody let go of them.
        self.tap.spoil();
        let Some(keyboard) = self.seat.get_keyboard() else {
            return;
        };
        let codes: Vec<Keycode> = keyboard.with_pressed_keysyms(|keys| {
            keys.iter().filter(|key| key.raw_syms().iter().any(|sym| lost(*sym))).map(|key| key.raw_code()).collect()
        });
        for code in codes {
            self.dispatch_key(code, KeyState::Released);
        }
    }

    pub fn dispatch_key(&mut self, keycode: Keycode, key_state: KeyState) {
        if self.wake_gate(crate::input::wake::WakeInput::Key { code: keycode.raw(), pressed: key_state == KeyState::Pressed }) {
            return;
        }
        self.note_input();
        if key_state == KeyState::Pressed {
            self.asking.note_press(std::time::Instant::now());
        }
        let Some(keyboard) = self.seat.get_keyboard() else {
            return;
        };
        let serial = SERIAL_COUNTER.next_serial();
        let time = self.input_time();

        // Read before `input`: the filter runs under the keyboard's lock.
        let inhibited = self.shortcuts_inhibited();
        let reserved_only = inhibited || self.ime_keyboard_grabbed();
        let (may_travel, carrying) = (self.may_travel(), self.carrying());
        let (now, held) = (std::time::Instant::now(), keyboard.modifier_state());
        let alone = !(held.ctrl || held.alt || held.shift || held.logo);
        let (mut tapped, mut typed) = (None, false);
        let (filtered, mods_changed) = keyboard.input_intercept::<FilterResult<Handled>, _>(self, keycode, key_state, |data, mods, handle| {
            if key_state != KeyState::Pressed {
                tapped = data.tap.released(keycode.raw(), now, Duration::from_secs_f32(data.config.input.tap_ms / 1000.0));
                data.drawer_key_up(keycode.raw());
                data.panel_key_up(keycode.raw());
                data.choosing_key_up(keycode.raw());
                data.password_key_up(keycode.raw());
                let kept = data.kept_keys.released(keycode.raw());
                if data.travel.took_key(keycode.raw()) {
                    return FilterResult::Intercept(Handled::Walk);
                }
                if !data.session_locked() && data.shell.is_talk_key(keycode.raw()) {
                    return FilterResult::Intercept(Handled::TalkKeyUp);
                }
                return if kept { FilterResult::Intercept(Handled::Unheard) } else { FilterResult::Forward };
            }
            let sym = handle.modified_sym();
            data.tap.pressed(keycode.raw(), sym.raw(), alone, now);
            // Nested with a grabbed touchpad, the way to get it back must work whatever else holds the keys.
            if data.is_grab_release_chord(mods, sym) {
                return FilterResult::Intercept(Handled::ReleaseGrab);
            }
            // Whoever needs it needs it everywhere: on the lock screen, and in an app that takes every key.
            let bound = data.keybindings.get(&key_combo(mods, sym));
            if let Some(action @ Action::Magnifier(_)) = bound {
                return FilterResult::Intercept(Handled::Act(action.clone()));
            }
            typed = bound.is_none() && !mods.logo && !sym.is_modifier_key();
            if let Some(route) = data.locked_key_route(mods, sym) {
                return route;
            }
            if data.shell.password.is_open() {
                return FilterResult::Intercept(data.password_key_route(mods, sym));
            }
            if let Some(route) = data.closing_key_route(mods, sym) {
                return route;
            }
            // Fixed, like the VT keys: in "menu" mode the power key never reaches a client.
            if sym.raw() == keysyms::KEY_XF86PowerOff && data.power_key_menu(&data.config) {
                return FilterResult::Intercept(Handled::PowerKey);
            }
            if data.choosing_a_picture() {
                return FilterResult::Intercept(data.choosing_key_route(mods, sym));
            }
            if data.switching() && sym.raw() == keysyms::KEY_Escape {
                return FilterResult::Intercept(Handled::CancelSwitch);
            }
            if data.switching.is_some() && matches!(sym.raw(), keysyms::KEY_Return | keysyms::KEY_KP_Enter) {
                return FilterResult::Intercept(Handled::TileCandidate);
            }
            if (data.drag.is_some() || data.pull.is_some() || data.holding_a_line()) && sym.raw() == keysyms::KEY_Escape {
                return FilterResult::Intercept(Handled::PutBack);
            }
            if data.shell.drawer.is_open() {
                return FilterResult::Intercept(data.drawer_key_route(mods, sym));
            }
            // Fixed, not configurable: the way out must not depend on the config being sane.
            if mods.logo && sym.raw() == keysyms::KEY_Escape && data.escapable() {
                return FilterResult::Intercept(Handled::Escape);
            }
            // An open menu grabs the keyboard outright, so arrow keys drive it
            // instead of reaching whichever client still holds focus underneath.
            if data.shell.menu_is_open() {
                if data.shell.panel_has_keys() && bound == Some(&Action::ControlCentre) {
                    return FilterResult::Intercept(Handled::Act(Action::ControlCentre));
                }
                return FilterResult::Intercept(Handled::Menu(sym));
            }
            if data.renaming() {
                return FilterResult::Intercept(Handled::Rename(sym));
            }
            if data.shell.panel_has_keys() {
                return FilterResult::Intercept(data.panel_key_route(mods, sym));
            }
            // A focused HUD text input takes every key, not the client underneath.
            if data.shell.hud_input_focused() {
                return FilterResult::Intercept(Handled::Input(sym));
            }
            if let Some(key) = data.frozen_key(mods, sym) {
                return FilterResult::Intercept(Handled::Frozen(key));
            }
            if carrying && walks(keycode.raw()) {
                return FilterResult::Intercept(Handled::Walk);
            }
            if may_travel && data.travel.takes_key(keycode.raw(), data.keybindings.contains_key(&key_combo(mods, sym))) {
                return FilterResult::Intercept(Handled::Walk);
            }
            if reserved_only {
                return data.reserved_key_route(mods, sym, !inhibited);
            }
            if data.shell.agent.phase() == crate::shell::agent::AgentPhase::Listening
                && sym.raw() == keysyms::KEY_Escape
            {
                return FilterResult::Intercept(Handled::CancelListening);
            }
            // Starting to type while it listens switches to typing mode.
            if data.shell.agent.phase() == crate::shell::agent::AgentPhase::Listening
                && !mods.ctrl
                && !mods.alt
                && !mods.logo
                && let Some(ch) = sym.key_char().filter(|c| !c.is_control())
            {
                return FilterResult::Intercept(Handled::TypeInstead(ch.to_string()));
            }
            if data.shell.orb_expanded() && sym.raw() == keysyms::KEY_Escape {
                return FilterResult::Intercept(Handled::CloseCard);
            }
            if data.waiting.you_wait() && sym.raw() == keysyms::KEY_Escape && !(mods.ctrl || mods.alt || mods.shift || mods.logo) {
                return FilterResult::Intercept(Handled::StopWaiting);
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
        if typed {
            self.magnifier_typed();
        }
        let mods = keyboard.modifier_state();
        let filtered = match filtered {
            FilterResult::Intercept(Handled::Instead(action)) => {
                self.shell_do(|f| {
                    f.close_drawer();
                    if f.panel_has_keys() {
                        f.close_orb();
                    }
                });
                FilterResult::Intercept(Handled::Act(action))
            }
            other => other,
        };
        let kept = matches!(filtered, FilterResult::Intercept(_));
        if key_state == KeyState::Pressed {
            self.kept_keys.pressed(keycode.raw(), kept);
        }
        self.kept_keys.modifiers_due |= kept && mods_changed;
        let handled = match filtered {
            FilterResult::Intercept(handled) => Some(handled),
            FilterResult::Forward => {
                self.tell_modifiers();
                // An input method can only be told along with a key.
                let mods_changed = mods_changed || self.ime_keyboard_grabbed() && std::mem::take(&mut self.kept_keys.modifiers_due);
                // A switch ends on its modifier's release. Focus moves before the release is
                // forwarded, so the window left behind never sees a lone Alt tap (a menu bar
                // toggle in some apps) and the new one gets the release of a key it entered with.
                self.switch_keys_released(&mods);
                self.travel_modifiers(&mods);
                keyboard.input_forward(self, keycode, key_state, serial, time, mods_changed);
                if key_state == KeyState::Pressed
                    && let Some(focus) = keyboard.current_focus()
                {
                    self.ask_for_a_sign(&focus);
                }
                None
            }
        };
        if let Some(Handled::Act(action)) = &handled {
            self.travel_shortcut(action);
        }
        match handled {
            Some(Handled::Act(Action::Agent)) => self.shell_do(|f| f.talk_key_down(keycode.raw())),
            Some(Handled::Act(Action::FocusNext)) => self.switch_windows(true, &mods),
            Some(Handled::Act(Action::FocusPrev)) => self.switch_windows(false, &mods),
            Some(Handled::Act(Action::NextVillage)) => self.switch_villages(true, &mods),
            Some(Handled::Act(Action::PrevVillage)) => self.switch_villages(false, &mods),
            Some(Handled::CancelSwitch) => self.finish_switch(false),
            Some(Handled::TileCandidate) => self.tile_candidate(),
            Some(Handled::PutBack) => self.cancel_drag(),
            Some(Handled::StopWaiting) => self.stop_waiting(),
            Some(Handled::Rename(sym)) => self.rename_key(sym),
            Some(Handled::Unheard) => {}
            Some(Handled::Act(action)) => self.run_action(action),
            Some(Handled::CancelListening) => {
                self.shell.cancel_listening();
            }
            Some(Handled::TalkKeyUp) => self.shell_do(|f| f.talk_key_up()),
            Some(Handled::TypeInstead(text)) => self.shell_do(|f| {
                f.type_while_listening(&text);
                f.take_keys();
            }),
            Some(Handled::Input(sym)) => self.hud_input_keysym(sym),
            Some(Handled::Menu(sym)) => self.shell_do(|f| menu_key(f, sym)),
            Some(Handled::CloseCard) => self.shell_do(|f| f.card_escape()),
            Some(Handled::Escape) => self.escape_focused_window(),
            Some(Handled::PowerKey) => self.power_key_pressed(),
            Some(Handled::ReleaseGrab) => self.release_borrowed_grabs(),
            Some(Handled::Drawer(sym, mods)) => self.drawer_keysym(keycode.raw(), sym, mods),
            Some(Handled::Password(sym, mods)) => self.password_keysym(keycode.raw(), sym, mods),
            Some(Handled::Closing(sym, mods)) => self.closing_keysym(sym, mods),
            Some(Handled::Frozen(key)) => self.press_frozen_key(key),
            Some(Handled::Choosing(sym, mods)) => self.choosing_key(keycode.raw(), sym, mods),
            Some(Handled::Panel(sym, mods)) => self.panel_keysym(keycode.raw(), sym, mods),
            Some(Handled::Instead(_)) => {}
            Some(Handled::Walk) => self.travel_key(keycode.raw(), key_state == KeyState::Pressed),
            None => {}
        }
        self.switch_keys_released(&mods);
        self.travel_modifiers(&mods);
        if let Some(sym) = tapped {
            self.tapped(sym);
        }
        // xkb's group options switch layouts inside the key itself.
        self.note_layout(true);
    }

    /// Tells the focused app of modifiers that changed under a kept key, once it has the keys again.
    pub(crate) fn tell_modifiers(&mut self) {
        let typing = self.shell.password.is_open() || self.closing_has_keys() || self.choosing_a_picture() || self.shell.panel_has_keys() || self.shell.menu_is_open() || self.shell.drawer.is_open() || self.renaming() || self.shell.hud_input_focused();
        if !self.kept_keys.modifiers_due || typing || self.ime_keyboard_grabbed() {
            return;
        }
        self.kept_keys.modifiers_due = false;
        let Some(keyboard) = self.seat.get_keyboard() else { return };
        if let Some(focus) = keyboard.current_focus() {
            let seat = self.seat.clone();
            focus.modifiers(&seat, self, keyboard.modifier_state(), SERIAL_COUNTER.next_serial());
        }
    }

    /// Runs `f` with the kept keys up, as far as Smithay knows: it lists every held key to a keyboard
    /// made while its app has the focus.
    pub(crate) fn with_kept_keys_up(&mut self, f: impl FnOnce(&mut Self)) {
        let Some(keyboard) = self.seat.get_keyboard() else { return f(self) };
        let mut kept: Vec<Keycode> = self.kept_keys.down.iter().map(|code| Keycode::new(*code)).collect();
        if kept.is_empty() {
            return f(self);
        }
        let held = keyboard.pressed_keys();
        // Not modifiers: pressing Caps Lock again would undo it.
        keyboard.with_xkb_state(self, |ctx| {
            let xkb = ctx.xkb().lock().unwrap();
            let layout = xkb.active_layout();
            kept.retain(|code| held.contains(code) && !xkb.raw_syms_for_key_in_layout(*code, layout).iter().any(|sym| sym.is_modifier_key()));
        });
        let set = |state: &mut Self, way| {
            for code in &kept {
                keyboard.input_intercept(state, *code, way, |_, _, _| ());
            }
        };
        set(self, KeyState::Released);
        f(self);
        set(self, KeyState::Pressed);
    }

    pub(crate) fn run_action(&mut self, action: Action) {
        match action {
            Action::Exec(cmd) => self.launch(&cmd),
            Action::Hook(spec) => self.run_hook(&spec),
            Action::CloseWindow => self.close_focused_window(),
            Action::Quit => self.should_quit = true,
            Action::ToggleScene => self.toggle_scene(),
            Action::SetScene(mode) => self.set_scene(mode),
            Action::ChangeVt(vt) => self.change_vt(vt),
            Action::Focus(direction) => self.focus_in_direction(direction),
            // Run from `dispatch_key`, which knows the modifiers that keep the switch open.
            Action::FocusNext | Action::FocusPrev => {}
            Action::NextVillage | Action::PrevVillage => {
                self.switch_villages(action == Action::NextVillage, &ModifiersState::default());
                self.finish_switch(true);
            }
            Action::Village(number) => self.go_to_village(number),
            Action::WorkspaceMenu => self.open_workspace_menu(),
            Action::NextMonitor => self.turn_to_next_monitor(),
            Action::MoveWindow(direction) => self.move_focused_window(direction),
            Action::ToggleGroup => self.toggle_group(),
            Action::TileFloor => self.tile_floor(),
            Action::Fullscreen => self.toggle_fullscreen(),
            Action::Minimize => {
                if let Some(entity) = self.focused_entity() {
                    self.send_back(entity);
                }
            }
            Action::Step(adjust) => self.walk_by(adjust.sign() * self.step_length(), 0.0),
            Action::Look(adjust) => self.wgpu_state.body.look_step(0.0, adjust.sign() * LOOK_STEP),
            Action::ResetView => self.reset_view(),
            Action::OrbCorner(corner) => self.shell_do(|f| f.set_orb_corner(corner)),
            Action::Agent => {}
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
                if self.brightness_step(adjust == Adjust::Increase) {
                    self.show_level(LevelKind::Brightness, None);
                }
            }
            Action::Media(command) => self.media_key(command),
            Action::Lock => self.lock_session(),
            Action::Layout(step) => self.step_layout(step),
            Action::Screenshot(shot) => self.capture_key(shot),
            Action::BugBundle => self.request_bundle(),
            Action::StopSharing => self.stop_sharing(),
            Action::Record => self.record_key(),
            Action::AppDrawer => self.toggle_drawer(),
            Action::ControlCentre => self.toggle_control_centre(),
            Action::Magnifier(how) => self.magnify(how),
            Action::ScreenOff => self.set_output_power(false, crate::shell::output_power::PowerCause::Action),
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

    /// While you choose what a picture is of, only what changes nothing in it works as always.
    fn choosing_key_route(&self, mods: &ModifiersState, sym: Keysym) -> Handled {
        if let Some(vt) = vt_switch_target(sym) {
            return Handled::Act(Action::ChangeVt(vt));
        }
        match self.keybindings.get(&key_combo(mods, sym)) {
            Some(action) if works_while_choosing(action) => Handled::Act(action.clone()),
            _ => Handled::Choosing(sym, *mods),
        }
    }

    /// While a password is asked for, only what changes nothing about that works as always.
    fn password_key_route(&self, mods: &ModifiersState, sym: Keysym) -> Handled {
        if let Some(vt) = vt_switch_target(sym) {
            return Handled::Act(Action::ChangeVt(vt));
        }
        match self.keybindings.get(&key_combo(mods, sym)) {
            Some(action) if works_meanwhile(action) => Handled::Act(action.clone()),
            _ => Handled::Password(sym, *mods),
        }
    }

    /// While the computer shuts down the keys are the card's, or the app's that stays. No shortcut opens anything.
    fn closing_key_route(&self, mods: &ModifiersState, sym: Keysym) -> Option<FilterResult<Handled>> {
        if !self.is_closing() {
            return None;
        }
        let act = |action: Action| Some(FilterResult::Intercept(Handled::Act(action)));
        if let Some(vt) = vt_switch_target(sym) {
            return act(Action::ChangeVt(vt));
        }
        match self.keybindings.get(&key_combo(mods, sym)) {
            Some(action) if works_meanwhile(action) => act(action.clone()),
            _ if self.closing_has_keys() || sym.raw() == keysyms::KEY_XF86PowerOff => Some(FilterResult::Intercept(Handled::Closing(sym, *mods))),
            Some(_) => Some(FilterResult::Intercept(Handled::Unheard)),
            None => Some(FilterResult::Forward),
        }
    }

    /// With the keys in the control centre no app hears one: it walks, it types, or it is a shortcut. One that goes
    /// elsewhere closes it.
    fn panel_key_route(&self, mods: &ModifiersState, sym: Keysym) -> Handled {
        if let Some(vt) = vt_switch_target(sym) {
            return Handled::Act(Action::ChangeVt(vt));
        }
        let typing = self.shell.hud_input_focused() && !leaves_a_field(sym);
        let own = panel_key(sym, mods).is_some() || sym.raw() == keysyms::KEY_Escape || (typing && !(mods.logo || mods.ctrl || mods.alt));
        match self.keybindings.get(&key_combo(mods, sym)) {
            Some(action) if *action == Action::ControlCentre || leaves_the_drawer_open(action) => Handled::Act(action.clone()),
            Some(action) if !own => Handled::Instead(action.clone()),
            _ if sym.raw() == keysyms::KEY_Escape => Handled::CloseCard,
            _ => Handled::Panel(sym, *mods),
        }
    }

    /// With the drawer open no app hears a key: it types, it chooses, or it is a shortcut.
    fn drawer_key_route(&self, mods: &ModifiersState, sym: Keysym) -> Handled {
        if let Some(vt) = vt_switch_target(sym) {
            return Handled::Act(Action::ChangeVt(vt));
        }
        if self.shell.menu_is_open() {
            return Handled::Menu(sym);
        }
        match self.keybindings.get(&key_combo(mods, sym)) {
            Some(action) if leaves_the_drawer_open(action) => Handled::Act(action.clone()),
            Some(action) if mods.logo || mods.ctrl || mods.alt => Handled::Instead(action.clone()),
            _ => Handled::Drawer(sym, *mods),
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

    pub(crate) fn hud_input_keysym(&mut self, sym: Keysym) {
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
            Some(key) => self.shell_do(|f| f.hud_input_key(key)),
            None => {
                if let Some(ch) = sym.key_char() {
                    self.shell.hud_input_text(&ch.to_string());
                }
            }
        }
    }

    /// the script must be executable.
    fn run_hook(&mut self, spec: &str) {
        let Some(hooks_dir) = SpatilConfig::config_dir().map(|d| d.join("hooks")) else {
            tracing::warn!("cannot run hook {spec:?}: no config dir");
            return;
        };
        let mut cmd = crate::shell::launch::shell_command(spec);
        crate::children::own_group(&mut cmd).current_dir(&hooks_dir);
        match crate::shell::launch::start(&mut cmd) {
            Ok(child) => {
                self.children.track(&child, spec);
            }
            Err(err) => tracing::warn!("failed to run hook {spec:?}: {err}"),
        }
    }

    fn close_focused_window(&mut self) {
        let Some(keyboard) = self.seat.get_keyboard() else {
            return;
        };
        let Some(focused) = keyboard.current_focus() else {
            return;
        };
        if self.close_by_key(&focused) {
            return;
        }
        if let Some(toplevel) = self.toplevels.iter().find(|t| *t.wl_surface() == focused).cloned() {
            self.ask_to_close(&toplevel);
        }
    }
}

fn key_combo(mods: &ModifiersState, sym: Keysym) -> KeyCombo {
    KeyCombo { ctrl: mods.ctrl, alt: mods.alt, shift: mods.shift, logo: mods.logo, sym: sym.raw() }.normalized()
}

fn menu_key(shell: &mut spatil_shell::Shell, sym: Keysym) {
    match sym.raw() {
        keysyms::KEY_Escape => {
            if !shell.menu_back() {
                shell.close_menu();
            }
        }
        keysyms::KEY_Up | keysyms::KEY_ISO_Left_Tab => shell.menu_step(-1),
        keysyms::KEY_Down | keysyms::KEY_Tab => shell.menu_step(1),
        keysyms::KEY_Left => {
            shell.menu_back();
        }
        keysyms::KEY_Right => {
            if let Some(index) = shell.menu_highlighted() {
                shell.menu_activate(index);
            }
        }
        keysyms::KEY_Return | keysyms::KEY_KP_Enter | keysyms::KEY_space => {
            if let Some(index) = shell.menu_highlighted() {
                shell.menu_activate(index);
            }
        }
        keysyms::KEY_Home => {
            shell.menu_home(false);
        }
        keysyms::KEY_End => {
            shell.menu_home(true);
        }
        _ => {}
    }
}

#[cfg(test)]
#[path = "../tests/input/keyboard.rs"]
mod tests;
