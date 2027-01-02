use std::time::Duration;

use smithay::backend::input::{Axis, AxisSource, ButtonState};
use smithay::input::pointer::{AxisFrame, ButtonEvent, MotionEvent};
use smithay::utils::{Logical, Point, Serial, SERIAL_COUNTER};
use winit::dpi::PhysicalPosition;
use winit::event::{ElementState, MouseButton, MouseScrollDelta};

use crate::input::drag::{BTN_LEFT, BTN_MIDDLE, BTN_RIGHT};
use crate::input::raycast::{raycast_entity, raycast_surface};
use crate::scene::components::WaylandSurface;
use crate::state::SpatilState;
use crate::state::subsurfaces::carrier_of;

/// After this long without input, the orb and the idle stages may have noticed.
const AWAY: Duration = Duration::from_secs(1);

impl SpatilState {
    /// Activity: the one idle clock, and ext_idle_notify's.
    pub fn note_input(&mut self) {
        self.wake("input");
        self.saw_input();
    }

    /// The same for a pointer that moves: what that changes on the screen is looked at apart.
    pub(crate) fn saw_input(&mut self) {
        if self.last_input.elapsed() > AWAY {
            self.wake("input after a pause");
        }
        self.last_input = std::time::Instant::now();
        self.idle_notifier_state.notify_activity(&self.seat);
        self.idle_input();
    }

    /// Nested: `position` is in output `index`'s window, in its pixels.
    pub fn handle_pointer_motion(&mut self, index: usize, position: PhysicalPosition<f64>) {
        if self.travel.host_locked() {
            return;
        }
        let (origin, scale) = self.outputs.get(index).map_or((Point::default(), 1.0), |o| (o.position.to_f64(), o.scale));
        let at = origin + Point::from((position.x / scale, position.y / scale));
        self.dispatch_constrained_motion(self.pointed_through(at));
    }

    pub fn dispatch_pointer_motion_absolute(&mut self, x: f64, y: f64) {
        if self.wake_gate(crate::input::wake::WakeInput::Motion) {
            return;
        }
        self.saw_input();
        let before = self.pointed_at();
        self.pointer_location = (x, y).into();
        self.magnifier_pointed();
        self.point_again();
        if before.0 || self.pointed_at() != before || self.shell_feels(|shell| shell.feels_pointer()) {
            self.wake("the pointer");
        }
        self.redraw.pointer = true;
    }

    /// Whether every movement of the pointer shows, and which name it is on.
    fn pointed_at(&self) -> (bool, Option<u32>) {
        let shows = self.cursor.hud_hover || self.drag.is_some() || self.busy_with_a_window() || self.holding_a_line() || self.choosing_a_picture() || self.travel.going();
        (shows, self.names.over())
    }

    /// Settles what is under the pointer, as if it had just moved to where it is.
    pub(crate) fn point_again(&mut self) {
        if self.session_locked() {
            self.locked_pointer_motion();
            return;
        }
        if self.choosing_motion() {
            return;
        }
        let hover = self.shell_feels(|f| f.pointer_hover(f.pointer));
        self.cursor.hud_hover = hover.over_hud;
        self.move_hw_cursor();
        // A dragged orb carries the shell onto the output the pointer crosses to.
        if self.shell.orb_dragging()
            && let Some(here) = self.outputs.at(self.pointer_location).map(|s| s.name().to_string())
            && self.hud_slot().is_some_and(|h| h.name() != here)
        {
            self.hud_output = Some(here);
            self.sync_hud();
        }
        if self.shell_feels(|f| f.orb_drag_motion(f.pointer)) {
            return;
        }
        if self.drag_name() {
            return;
        }
        self.point_at_name(hover.over_hud);
        // A live drag owns the pointer; the client sees nothing until release.
        if self.update_drag(self.pointer_location) || self.update_resize(self.pointer_location) || self.update_line(self.pointer_location) {
            self.follow_window_grab();
            return;
        }
        let Some(pointer) = self.seat.get_pointer() else {
            return;
        };
        let location = self.pointer_location;
        let on_line = !hover.over_hud && self.hover_frozen(location);
        let focus = if hover.on_orb || self.names.hovered() || on_line {
            None
        } else {
            self.layer_surface_under(location)
                .or_else(|| raycast_surface(self, location))
                .map(|(surface, hit)| (surface, location - hit))
        };
        let serial = SERIAL_COUNTER.next_serial();
        let time = self.input_time();
        pointer.motion(self, focus, &MotionEvent { location, serial, time });
        pointer.frame(self);
        self.refresh_pointer_constraint();
    }

    pub fn handle_pointer_button(&mut self, button: MouseButton, state: ElementState) {
        let button_code = match button {
            MouseButton::Left => BTN_LEFT,
            MouseButton::Right => BTN_RIGHT,
            MouseButton::Middle => BTN_MIDDLE,
            MouseButton::Forward => 0x115,
            MouseButton::Back => 0x116,
            MouseButton::Other(b) => b as u32,
        };
        let button_state = match state {
            ElementState::Pressed => ButtonState::Pressed,
            ElementState::Released => ButtonState::Released,
        };
        self.dispatch_pointer_button(button_code, button_state);
    }

    pub fn dispatch_pointer_button(&mut self, button_code: u32, button_state: ButtonState) {
        if button_state == ButtonState::Released && self.shell.let_go() {
            self.wake("what was held down");
        }
        if self.wake_gate(crate::input::wake::WakeInput::Button { code: button_code, pressed: button_state == ButtonState::Pressed }) {
            return;
        }
        self.note_input();
        if button_state == ButtonState::Pressed {
            self.asking.note_press(std::time::Instant::now());
        }
        self.tap.spoil();
        self.magnifier_pointed();
        if self.session_locked() {
            self.locked_pointer_button(button_code, button_state);
            return;
        }
        if self.release_frozen(button_code, button_state, button_code == BTN_LEFT) {
            return;
        }
        if self.choosing_button(button_code, button_state) {
            return;
        }
        if self.password_button(button_code, button_state) || self.closing_button(button_code, button_state) || self.drawer_button(button_code, button_state) {
            return;
        }
        if self.travel_button(button_code, button_state) {
            return;
        }
        // A client's move/resize grab ends on its own release, which nothing above it may eat.
        if self.window_grab_active() {
            if let Some(pointer) = self.seat.get_pointer() {
                let serial = SERIAL_COUNTER.next_serial();
                let time = self.input_time();
                let event = ButtonEvent { serial, time, button: button_code, state: button_state };
                pointer.button(self, &event);
                pointer.frame(self);
            }
            return;
        }
        if self.shell.menu_is_open() {
            if button_state == ButtonState::Pressed {
                self.shell_do(|f| f.menu_press(f.pointer));
            }
            return;
        }
        if button_state == ButtonState::Released && self.shell_do(|f| f.orb_release()) {
            return;
        }
        if button_state == ButtonState::Released && self.shell_do(|f| f.card_release()) {
            return;
        }
        if button_state == ButtonState::Released && (self.release_name(button_code) || self.end_drag() || button_code == BTN_LEFT && self.end_line()) {
            return;
        }
        if button_state == ButtonState::Pressed
            && button_code == BTN_LEFT
            && self.shell_do(|f| f.crown_press(f.pointer))
        {
            return;
        }
        if button_state == ButtonState::Released && self.shell.crown_contains(self.hud_point(self.pointer_location)) {
            return;
        }
        // Level's strip is not interactive, but it lies over the world: nothing reaches through.
        if self.shell.level_contains(self.hud_point(self.pointer_location)) && !self.shell.orb_contains(self.hud_point(self.pointer_location)) {
            return;
        }
        if button_state == ButtonState::Pressed
            && self.module_press(self.pointer_location, button_code)
        {
            return;
        }
        if button_state == ButtonState::Pressed && self.shell_do(|f| f.card_press(f.pointer)) {
            return;
        }
        if button_state == ButtonState::Released && self.shell.card_contains(self.hud_point(self.pointer_location)) {
            return;
        }
        if button_state == ButtonState::Pressed && self.shell_do(|f| f.banner_press(f.pointer)) {
            return;
        }
        if button_state == ButtonState::Released && self.shell.banner_contains(self.hud_point(self.pointer_location)) {
            return;
        }
        if button_state == ButtonState::Pressed
            && button_code == BTN_LEFT
            && self.shell_do(|f| f.orb_press(f.pointer))
        {
            return;
        }
        let on_hud = self.layer_surface_under(self.pointer_location).is_some();
        if button_state == ButtonState::Pressed && (self.renaming() || !on_hud) && self.press_name(button_code) {
            return;
        }
        if button_state == ButtonState::Pressed && !on_hud {
            let hit = raycast_entity(self, self.pointer_location).map(|h| h.entity);
            self.dismiss_on_backdrop(hit);
            if hit.is_none() && self.in_the_gap(self.pointer_location) {
                if button_code != BTN_LEFT || !self.pick_up_line(self.pointer_location) {
                    self.travel.keep_button(button_code);
                }
                return;
            }
            if self.begin_drag(button_code, self.pointer_location) {
                return;
            }
            if self.press_frozen(button_code, button_code == BTN_LEFT, self.pointer_location) {
                return;
            }
            if let Some(hit) = hit.filter(|hit| self.is_somewhere_to_go(*hit, self.pointer_location)) {
                self.travel.keep_button(button_code);
                self.go_to_window(self.window_entity(hit));
                self.point_if_still();
                return;
            }
        }

        let Some(pointer) = self.seat.get_pointer() else {
            return;
        };
        let serial = SERIAL_COUNTER.next_serial();
        let time = self.input_time();

        if button_state == ButtonState::Pressed {
            self.focus_at(self.pointer_location, serial);
        }

        pointer.button(
            self,
            &ButtonEvent {
                serial,
                time,
                button: button_code,
                state: button_state,
            },
        );
        pointer.frame(self);
    }

    /// `lifted`: the fingers left the trackpad.
    pub fn handle_pointer_axis(&mut self, delta: MouseScrollDelta, lifted: bool) {
        let time = self.input_time();
        let frame = match delta {
            MouseScrollDelta::LineDelta(x, y) => {
                let mut frame = AxisFrame::new(time).source(AxisSource::Wheel);
                if x != 0.0 {
                    frame = frame.v120(Axis::Horizontal, (-x * 120.0) as i32);
                }
                if y != 0.0 {
                    frame = frame.v120(Axis::Vertical, (-y * 120.0) as i32);
                }
                frame
            }
            MouseScrollDelta::PixelDelta(pos) => {
                let mut frame = AxisFrame::new(time).source(AxisSource::Finger);
                if pos.x != 0.0 {
                    frame = frame.value(Axis::Horizontal, -pos.x);
                }
                if pos.y != 0.0 {
                    frame = frame.value(Axis::Vertical, -pos.y);
                }
                if lifted {
                    frame = frame.stop(Axis::Horizontal).stop(Axis::Vertical);
                }
                frame
            }
        };
        self.dispatch_pointer_axis(frame);
    }

    pub fn dispatch_pointer_axis(&mut self, frame: AxisFrame) {
        if self.wake_gate(crate::input::wake::WakeInput::Scroll) {
            return;
        }
        self.note_input();
        self.tap.spoil();
        if let Some(steps) = wheel_steps(&frame).filter(|_| self.magnifier_modifiers()) {
            self.magnify_by(steps);
            return;
        }
        let walked = self.travel.scroll_goes_on(&frame);
        if self.session_locked() {
            if let Some(pointer) = self.seat.get_pointer() {
                pointer.axis(self, frame);
                pointer.frame(self);
            }
            return;
        }
        if self.choosing_a_picture() {
            if let Some(steps) = wheel_steps(&frame) {
                self.choosing_wheel(steps);
            }
            self.travel.scroll_began(&frame);
            return;
        }
        if self.password_axis(&frame) || self.drawer_axis(&frame) {
            return;
        }
        let (up, right) = wheel_notches(&frame);
        if self.travel.going() {
            self.travel_wheel(up, right);
            self.travel.scroll_began(&frame);
            return;
        }
        if walked {
            return;
        }
        if let Some(steps) = wheel_steps(&frame)
            && self.shell_do(|f| f.crown_scroll(f.pointer, steps))
        {
            return;
        }
        if self.shell.level_contains(self.hud_point(self.pointer_location)) {
            return;
        }
        if let Some(steps) = wheel_steps(&frame)
            && self.module_scroll(self.pointer_location, -steps.round() as i32)
        {
            return;
        }
        if let Some(steps) = wheel_steps(&frame)
            && self.shell_do(|f| f.card_scroll(f.pointer, steps))
        {
            return;
        }
        if let Some(steps) = wheel_steps(&frame)
            && self.wheel_depth(steps)
        {
            return;
        }
        if (up, right) != (0.0, 0.0) && self.travel_wheel(up, right) {
            self.travel.scroll_began(&frame);
            return;
        }
        let Some(pointer) = self.seat.get_pointer() else {
            return;
        };
        pointer.axis(self, frame);
        pointer.frame(self);
    }
}

impl SpatilState {
    /// Click-to-focus, for a press or a touch at `location`.
    pub(crate) fn focus_at(&mut self, location: Point<f64, Logical>, serial: Serial) {
        let Some(keyboard) = self.seat.get_keyboard() else {
            return;
        };
        if keyboard.is_grabbed() || self.exclusive_layer().is_some() {
            return;
        }
        match self.layer_surface_under(location).map(|(surface, _)| surface) {
            Some(surface) => {
                if self.layer_accepts_focus(&surface) {
                    keyboard.set_focus(self, Some(surface), serial);
                }
            }
            None => {
                let hit = raycast_entity(self, location);
                let modal = hit.as_ref().and_then(|hit| self.modal_redirect(self.window_entity(hit.entity)));
                let focus = match modal {
                    Some(dialog) => self.world.get::<&WaylandSurface>(dialog).ok().map(|s| s.surface.clone()),
                    // Never a part of a window, such as its title bar: the app would think it lost the keyboard.
                    None => hit.map(|hit| carrier_of(&hit.surface)),
                };
                match focus {
                    Some(surface) => {
                        keyboard.set_focus(self, Some(surface.clone()), serial);
                        self.ask_for_a_sign(&surface);
                    }
                    None => self.drop_focus(),
                }
            }
        }
    }

    /// Every lock surface covers its output from the origin, so surface-local is screen space.
    fn locked_pointer_motion(&mut self) {
        let location = self.pointer_location;
        self.move_hw_cursor();
        let Some(pointer) = self.seat.get_pointer() else {
            return;
        };
        let focus = self.lock_surface_under_pointer();
        let serial = SERIAL_COUNTER.next_serial();
        let time = self.input_time();
        pointer.motion(self, focus, &MotionEvent { location, serial, time });
        pointer.frame(self);
        self.refresh_pointer_constraint();
    }

    fn locked_pointer_button(&mut self, button: u32, state: ButtonState) {
        let serial = SERIAL_COUNTER.next_serial();
        let time = self.input_time();
        if state == ButtonState::Pressed
            && let Some((surface, _)) = self.lock_surface_under_pointer()
            && let Some(keyboard) = self.seat.get_keyboard()
        {
            keyboard.set_focus(self, Some(surface), serial);
        }
        if let Some(pointer) = self.seat.get_pointer() {
            pointer.button(self, &ButtonEvent { serial, time, button, state });
            pointer.frame(self);
        }
    }
}

fn wheel_steps(frame: &AxisFrame) -> Option<f32> {
    if let Some((_, v120)) = frame.v120
        && v120 != 0
    {
        return Some(-v120 as f32 / 120.0);
    }
    // Touchpad scroll is continuous pixels; approximate a notch.
    let (_, value) = frame.axis;
    (value.abs() > f64::EPSILON).then(|| -value as f32 / CONTINUOUS_PER_NOTCH)
}

/// Notches up and to the right.
fn wheel_notches(frame: &AxisFrame) -> (f32, f32) {
    let (x, y) = match frame.v120 {
        Some((x, y)) => (x as f32 / 120.0, y as f32 / 120.0),
        None => (frame.axis.0 as f32 / CONTINUOUS_PER_NOTCH, frame.axis.1 as f32 / CONTINUOUS_PER_NOTCH),
    };
    (-y, x)
}

const CONTINUOUS_PER_NOTCH: f32 = 10.0;
