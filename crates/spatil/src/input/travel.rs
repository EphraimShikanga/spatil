//! Travelling: the world modifier turns the mouse, the wheel and WASD into your eyes and feet.

use hecs::Entity;
use smithay::backend::input::{AxisSource, ButtonState};
use smithay::input::keyboard::ModifiersState;
use smithay::input::pointer::{AxisFrame, MotionEvent};
use smithay::utils::{Logical, Point, SERIAL_COUNTER};
use spatil_config::{Action, Modifier};
use spatil_world::body::Walk;
use winit::dpi::PhysicalPosition;
use winit::window::CursorGrabMode;

use crate::input::drag::{BTN_LEFT, held};
use crate::input::raycast::raycast_entity;
use crate::state::SpatilState;

/// How far the mouse may drift under the modifier before it turns your head, in pixels.
const SLACK: f64 = 4.0;

// W, A, S and D by where they are on the board, as xkb keycodes.
const FORWARD: u32 = 25;
const LEFT: u32 = 38;
const BACK: u32 = 39;
const RIGHT: u32 = 40;

#[derive(Debug, Clone, Copy, PartialEq, Default)]
enum Phase {
    #[default]
    Idle,
    /// The modifier is down and nothing has come of it. Once `spent` on something else, moving
    /// the mouse no longer starts a trip.
    Ready { moved: (f64, f64), spent: bool },
    /// On the way. `at` is where an absolute pointer was last seen.
    Going { at: Point<f64, Logical> },
}

#[derive(Debug, Default)]
pub struct Travelling {
    phase: Phase,
    /// The modifier is the only one held.
    alone: bool,
    /// Keys and buttons whose press went to the trip, so no app may see the release.
    keys: Vec<u32>,
    buttons: Vec<u32>,
    /// Two fingers that walked are still on the trackpad.
    scrolling: bool,
    host_locked: bool,
}

impl Travelling {
    pub fn going(&self) -> bool {
        matches!(self.phase, Phase::Going { .. })
    }

    /// Nested: the host holds its pointer still, so only its relative motion counts.
    pub fn host_locked(&self) -> bool {
        self.host_locked
    }

    fn ready(&self) -> bool {
        self.alone && matches!(self.phase, Phase::Ready { .. })
    }

    /// The modifier was used for something else.
    fn spend(&mut self) {
        if let Phase::Ready { spent, .. } = &mut self.phase {
            *spent = true;
        }
    }

    /// Adds mouse motion under the modifier; true once it is enough to set out.
    fn drift(&mut self, delta: Point<f64, Logical>) -> bool {
        match &mut self.phase {
            Phase::Ready { moved, spent: false } if self.alone => {
                moved.0 += delta.x;
                moved.1 += delta.y;
                moved.0.hypot(moved.1) > SLACK
            }
            _ => false,
        }
    }

    /// Whether a key press is a walking key. A user's own binding wins until you're on the way.
    pub fn takes_key(&self, code: u32, bound: bool) -> bool {
        walks(code) && (self.going() || (self.ready() && !bound))
    }

    /// Whether this key's press was a walking key.
    pub fn took_key(&self, code: u32) -> bool {
        self.keys.contains(&code)
    }

    /// No app may see this button come up.
    pub fn keep_button(&mut self, code: u32) {
        self.buttons.push(code);
    }

    /// Two fingers walked: until they lift, their scroll is nobody else's.
    pub fn scroll_began(&mut self, frame: &AxisFrame) {
        self.scrolling = frame.source == Some(AxisSource::Finger) && !lifts(frame);
    }

    /// Whether this belongs to a scroll that walked. Ends it when the fingers lift.
    pub fn scroll_goes_on(&mut self, frame: &AxisFrame) -> bool {
        let walked = self.scrolling && frame.source == Some(AxisSource::Finger);
        if walked && lifts(frame) {
            self.scrolling = false;
        }
        walked
    }

    /// Forward and right, at most one long.
    fn heading(&self) -> (f32, f32) {
        let on = |code| if self.keys.contains(&code) { 1.0f32 } else { 0.0 };
        let (forward, right) = (on(FORWARD) - on(BACK), on(RIGHT) - on(LEFT));
        let length = forward.hypot(right).max(1.0);
        (forward / length, right / length)
    }
}

pub(crate) fn walks(code: u32) -> bool {
    matches!(code, FORWARD | LEFT | BACK | RIGHT)
}

fn lifts(frame: &AxisFrame) -> bool {
    (frame.stop.0 || frame.stop.1) && frame.axis == (0.0, 0.0)
}

fn only(modifier: Modifier, mods: &ModifiersState) -> bool {
    held(modifier, mods) && [mods.ctrl, mods.alt, mods.shift, mods.logo].iter().filter(|m| **m).count() == 1
}

/// Shortcuts you can use without stopping.
fn keeps_travelling(action: &Action) -> bool {
    matches!(
        action,
        Action::Step(_)
            | Action::Look(_)
            | Action::ResetView
            | Action::Volume(_)
            | Action::VolumeMute
            | Action::MicMute
            | Action::Brightness(_)
            | Action::Media(_)
            | Action::Screenshot(_)
            | Action::BugBundle
            | Action::StopSharing
            | Action::Record
            | Action::Magnifier(_)
    )
}

impl SpatilState {
    /// Locked, or a window is fullscreen, being switched to, dragged or resized.
    pub(crate) fn busy_with_a_window(&self) -> bool {
        self.world_is_modal() || self.handling_a_window()
    }

    /// Locked, or a window is being switched to, dragged or resized.
    pub(crate) fn handling_a_window(&self) -> bool {
        self.session_locked()
            || self.switching()
            || self.choosing_a_picture()
            || self.shell.password.is_open()
            || self.drag.is_some()
            || self.pull.is_some()
            || self.holding_a_line()
            || self.resize.as_ref().is_some_and(|r| !r.released)
            || self.window_grab_active()
    }

    /// Whether anything else has the pointer, the keys or the view. Not for use under the keyboard's lock.
    pub(crate) fn may_travel(&self) -> bool {
        !self.busy_with_a_window()
            && !self.is_closing()
            && !self.shortcuts_inhibited()
            && !self.shell.menu_is_open()
            && !self.shell.drawer.is_open()
            && !self.renaming()
            && !self.shell.hud_input_focused()
            && !self.shell.orb_dragging()
            && !self.seat.get_pointer().is_some_and(|p| p.is_grabbed())
    }

    /// After every key: the modifier came down or went up.
    pub(crate) fn travel_modifiers(&mut self, mods: &ModifiersState) {
        let modifier = self.config.input.modifier();
        self.travel.alone = only(modifier, mods);
        match (self.travel.phase, held(modifier, mods)) {
            (Phase::Idle, true) => self.travel.phase = Phase::Ready { moved: (0.0, 0.0), spent: false },
            (Phase::Ready { .. }, false) => self.travel.phase = Phase::Idle,
            (Phase::Going { .. }, false) => self.let_go(),
            _ => {}
        }
    }

    pub(crate) fn travel_shortcut(&mut self, action: &Action) {
        if !keeps_travelling(action) {
            self.stop_travelling();
            self.travel.spend();
        }
    }

    pub(crate) fn travel_key(&mut self, code: u32, down: bool) {
        self.travel.keys.retain(|k| *k != code);
        if down {
            self.travel.keys.push(code);
            self.set_out_travelling(self.pointer_location);
        }
    }

    /// Mouse motion by `delta`; true when it turned your head instead of moving the pointer.
    pub(crate) fn travel_motion(&mut self, delta: Point<f64, Logical>, at: Option<Point<f64, Logical>>) -> bool {
        self.tap.moved(delta.x, delta.y);
        if let Phase::Going { at: seen } = &mut self.travel.phase {
            *seen = at.unwrap_or(*seen);
            self.note_input();
            self.cursor.touched = false;
            let speed = self.config.input.look_speed;
            self.look_by(delta.x as f32 * speed, -delta.y as f32 * speed);
            return true;
        }
        self.travel.drift(delta) && self.set_out_travelling(at.unwrap_or(self.pointer_location))
    }

    /// The motion since the host's pointer was last seen at a place.
    pub(crate) fn travel_delta(&self, target: Point<f64, Logical>) -> Point<f64, Logical> {
        match self.travel.phase {
            Phase::Going { at } => target - at,
            _ => target - self.pointer_location,
        }
    }

    /// Wheel notches up and to the right; true when they were steps.
    pub(crate) fn travel_wheel(&mut self, up: f32, right: f32) -> bool {
        if !self.travel.going() && !(self.travel.ready() && self.set_out_travelling(self.pointer_location)) {
            return false;
        }
        let up = if self.config.input.invert_scroll { -up } else { up };
        let step = self.step_length();
        self.walk_by(up * step, right * step);
        true
    }

    /// True when the button belongs to the trip.
    pub(crate) fn travel_button(&mut self, code: u32, state: ButtonState) -> bool {
        let took = self.travel.buttons.contains(&code);
        self.travel.buttons.retain(|b| *b != code);
        if state == ButtonState::Released {
            return took;
        }
        if !self.travel.going() {
            self.travel.spend();
            return false;
        }
        self.travel.buttons.push(code);
        if code == BTN_LEFT {
            self.travel_to(self.pointer_location);
        }
        true
    }

    /// Ends the trip in front of the window at `location`, or in the workspace of that name.
    pub(crate) fn travel_to(&mut self, location: Point<f64, Logical>) {
        if let Some(name) = self.name_under(location) {
            self.stop_travelling();
            self.go_to_village(name.village);
            return self.point_if_still();
        }
        let Some(hit) = raycast_entity(self, location) else {
            return;
        };
        let window = self.window_entity(hit.entity);
        self.stop_travelling();
        self.go_to_window(window);
        self.point_if_still();
    }

    /// The window under the dot.
    fn window_ahead(&self) -> Option<Entity> {
        raycast_entity(self, self.pointer_location).map(|hit| self.window_entity(hit.entity))
    }

    /// Sets out, with an absolute pointer now at `at`. False when something else is going on.
    fn set_out_travelling(&mut self, at: Point<f64, Logical>) -> bool {
        if self.travel.going() {
            return true;
        }
        if !self.travel.alone || !self.may_travel() {
            return false;
        }
        self.note_input();
        self.sync_active_view();
        self.travel.phase = Phase::Going { at };
        self.wgpu_state.body.set_travelling(true);
        self.cursor.hud_hover = false;
        self.cursor.touched = false;
        if let Some(rect) = self.outputs.at(self.pointer_location).map(|s| s.rect().to_f64()) {
            self.pointer_location = rect.loc + rect.size.downscale(2.0).to_point();
        }
        self.move_hw_cursor();
        if let Some(pointer) = self.seat.get_pointer() {
            let (location, serial, time) = (self.pointer_location, SERIAL_COUNTER.next_serial(), self.input_time());
            pointer.motion(self, None, &MotionEvent { location, serial, time });
            pointer.frame(self);
        }
        self.refresh_pointer_constraint();
        self.travel.host_locked = self.lock_host_pointer();
        true
    }

    /// The modifier came up: to the window under the dot, or stay with nothing holding the keyboard.
    fn let_go(&mut self) {
        let window = self.window_ahead();
        self.stop_travelling();
        self.travel.phase = Phase::Idle;
        match window {
            Some(window) => self.go_to_window(window),
            None if self.exclusive_layer().is_none() => self.drop_focus(),
            None => {}
        }
        self.point_if_still();
    }

    /// On a trip, what's under the pointer is settled on arrival.
    pub(crate) fn point_if_still(&mut self) {
        if !self.wgpu_state.body.moving() {
            self.point_again();
        }
    }

    /// Ends the trip where you are; the modifier, still held, no longer starts one by mouse.
    pub(crate) fn stop_travelling(&mut self) {
        if !self.travel.going() {
            return;
        }
        self.travel.phase = Phase::Ready { moved: (0.0, 0.0), spent: true };
        self.wgpu_state.body.set_travelling(false);
        if std::mem::take(&mut self.travel.host_locked)
            && let Some(window) = self.host_window()
            && let Err(err) = window.set_cursor_grab(CursorGrabMode::None)
        {
            tracing::warn!("the host kept its pointer locked: {err}");
        }
    }

    /// Every frame: how fast the walking keys ask you to go.
    pub(crate) fn travel_pace(&mut self) -> Walk {
        let (forward, right) = self.travel.heading();
        let speed = self.config.input.walk_speed.max(0.0);
        let walk = Walk { forward: forward * speed, right: right * speed, ahead: self.pointer_ahead() };
        if self.carrying() {
            if (forward, right) != (0.0, 0.0) {
                self.carried();
            }
            return walk;
        }
        if !self.travel.going() {
            return Walk::default();
        }
        if !self.world_modifier_held() || !self.may_travel() {
            self.stop_travelling();
            self.point_again();
            return Walk::default();
        }
        walk
    }

    fn host_window(&self) -> Option<std::sync::Arc<winit::window::Window>> {
        let slot = self.outputs.at(self.pointer_location)?;
        slot.target.nested().map(|t| t.window.clone())
    }

    /// Nested: holds the host's pointer still, to come back in the middle of the window.
    fn lock_host_pointer(&self) -> bool {
        let Some(window) = self.host_window().filter(|w| w.has_focus()) else {
            return false;
        };
        let size = window.inner_size();
        let middle = PhysicalPosition::new(size.width as f64 / 2.0, size.height as f64 / 2.0);
        // Given now, not on release: the host only takes it with the window's next frame.
        let locked = window.set_cursor_grab(CursorGrabMode::Locked).is_ok() && window.set_cursor_position(middle).is_ok();
        if !locked {
            let _ = window.set_cursor_grab(CursorGrabMode::None);
        }
        locked
    }
}

#[cfg(test)]
#[path = "../tests/input/travel.rs"]
mod tests;
