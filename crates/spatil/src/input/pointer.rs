use smithay::backend::input::{Axis, AxisSource, ButtonState};
use smithay::input::pointer::{AxisFrame, ButtonEvent, MotionEvent};
use smithay::utils::{Logical, Point, Serial, SERIAL_COUNTER};
use winit::dpi::PhysicalPosition;
use winit::event::{ElementState, MouseButton, MouseScrollDelta};

use crate::input::drag::{BTN_LEFT, BTN_MIDDLE, BTN_RIGHT};
use crate::input::raycast::{raycast_entity, raycast_surface};
use crate::scene::components::WaylandSurface;
use crate::familiar::module::ModuleId;
use crate::state::SpatilState;

impl SpatilState {
    pub fn handle_pointer_motion(&mut self, position: PhysicalPosition<f64>) {
        self.dispatch_constrained_motion((position.x, position.y).into());
    }

    pub fn dispatch_pointer_motion_absolute(&mut self, x: f64, y: f64) {
        self.note_input();
        self.pointer_location = (x, y).into();
        self.pointer_moved = true;
        if self.session_locked() {
            self.locked_pointer_motion();
            return;
        }
        if self.menu_is_open() {
            self.menu_hover(self.pointer_location);
        }
        let hovered_module = self.module_at(self.pointer_location);
        let on_orb = self.orb_contains(self.pointer_location)
            || self.card_contains(self.pointer_location)
            || self.banner_contains(self.pointer_location)
            || self.crown_contains(self.pointer_location)
            || self.orb_dragging();
        self.crown_hover(self.pointer_location);
        self.set_orb_hover(on_orb);
        self.card_hover(self.pointer_location);
        // No hover tooltips on card items.
        let in_card = self.card_contains(self.pointer_location);
        self.cursor.hud_hover = on_orb
            || self.level_contains(self.pointer_location)
            || hovered_module.is_some()
            || (self.menu_is_open() && self.menu_contains(self.pointer_location));
        self.set_hovered_module(hovered_module.filter(|id| matches!(id, ModuleId::Tray(_)) && !in_card));
        // NDC cursor for the Aether parallax camera (y up), in output pixel space.
        let (w, h) = (
            self.wgpu_state.width.max(1) as f64,
            self.wgpu_state.height.max(1) as f64,
        );
        self.wgpu_state.pointer_ndc = [
            (x / w * 2.0 - 1.0) as f32,
            (1.0 - y / h * 2.0) as f32,
        ];
        self.move_hw_cursor();
        if self.orb_drag_motion(self.pointer_location) {
            return;
        }
        // A live drag owns the pointer; the client sees nothing until release.
        if self.update_drag(self.pointer_location) || self.update_resize(self.pointer_location) {
            self.follow_window_grab();
            return;
        }
        let Some(pointer) = self.seat.get_pointer() else {
            return;
        };
        let location = self.pointer_location;
        let focus = if on_orb {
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
        self.note_input();
        if self.session_locked() {
            self.locked_pointer_button(button_code, button_state);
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
        if self.menu_is_open() {
            if button_state == ButtonState::Pressed {
                match self.menu_at(self.pointer_location) {
                    Some(index) => self.menu_activate(index),
                    None if !self.menu_contains(self.pointer_location) => {
                        self.close_menu();
                    }
                    None => {}
                }
            }
            return;
        }
        if button_state == ButtonState::Released && self.orb_release() {
            return;
        }
        if button_state == ButtonState::Released && self.card_release() {
            return;
        }
        if button_state == ButtonState::Released && self.end_drag() {
            return;
        }
        if button_state == ButtonState::Pressed
            && button_code == BTN_LEFT
            && self.crown_press(self.pointer_location)
        {
            return;
        }
        if button_state == ButtonState::Released && self.crown_contains(self.pointer_location) {
            return;
        }
        // Level's strip is not interactive, but it lies over the world: nothing reaches through.
        if self.level_contains(self.pointer_location) && !self.orb_contains(self.pointer_location) {
            return;
        }
        if button_state == ButtonState::Pressed
            && self.module_press(self.pointer_location, button_code)
        {
            return;
        }
        if button_state == ButtonState::Pressed && self.card_press(self.pointer_location) {
            return;
        }
        if button_state == ButtonState::Released && self.card_contains(self.pointer_location) {
            return;
        }
        if button_state == ButtonState::Pressed && self.banner_press(self.pointer_location) {
            return;
        }
        if button_state == ButtonState::Released && self.banner_contains(self.pointer_location) {
            return;
        }
        if button_state == ButtonState::Pressed
            && button_code == BTN_LEFT
            && self.orb_press(self.pointer_location)
        {
            return;
        }
        let on_hud = self.layer_surface_under(self.pointer_location).is_some();
        if button_state == ButtonState::Pressed && !on_hud {
            let hit = raycast_entity(self, self.pointer_location).map(|h| h.entity);
            // A click on a minimized window brings it back rather than reaching the app.
            if let Some(window) = hit.map(|entity| self.window_entity(entity))
                && self.restore_window(window)
            {
                return;
            }
            if self.dismiss_on_backdrop(hit) {
                return;
            }
            if self.begin_drag(button_code, self.pointer_location) {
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

    pub fn handle_pointer_axis(&mut self, delta: MouseScrollDelta) {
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
                let mut frame = AxisFrame::new(time).source(AxisSource::Continuous);
                if pos.x != 0.0 {
                    frame = frame.value(Axis::Horizontal, -pos.x);
                }
                if pos.y != 0.0 {
                    frame = frame.value(Axis::Vertical, -pos.y);
                }
                frame
            }
        };
        self.dispatch_pointer_axis(frame);
    }

    pub fn dispatch_pointer_axis(&mut self, frame: AxisFrame) {
        self.note_input();
        if self.session_locked() {
            if let Some(pointer) = self.seat.get_pointer() {
                pointer.axis(self, frame);
                pointer.frame(self);
            }
            return;
        }
        if let Some(steps) = wheel_steps(&frame)
            && self.crown_scroll(self.pointer_location, steps)
        {
            return;
        }
        if self.level_contains(self.pointer_location) {
            return;
        }
        if let Some(steps) = wheel_steps(&frame)
            && self.module_scroll(self.pointer_location, -steps.round() as i32)
        {
            return;
        }
        if let Some(steps) = wheel_steps(&frame)
            && self.card_scroll(self.pointer_location, steps)
        {
            return;
        }
        // Vertical scroll under the world modifier is ours; horizontal and
        // unmodified scroll is the client's.
        if let Some(steps) = wheel_steps(&frame)
            && self.wheel_depth_or_zoom(steps)
        {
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
                    None => hit.map(|hit| hit.surface),
                };
                keyboard.set_focus(self, focus, serial);
            }
        }
    }

    /// Every lock surface covers its output from the origin, so surface-local is screen space.
    fn locked_pointer_motion(&mut self) {
        let (w, h) = (self.wgpu_state.width.max(1) as f64, self.wgpu_state.height.max(1) as f64);
        let location = self.pointer_location;
        self.wgpu_state.pointer_ndc = [(location.x / w * 2.0 - 1.0) as f32, (1.0 - location.y / h * 2.0) as f32];
        self.move_hw_cursor();
        let Some(pointer) = self.seat.get_pointer() else {
            return;
        };
        let focus = self.lock_surface_under_pointer().map(|surface| (surface, (0.0, 0.0).into()));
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
            && let Some(surface) = self.lock_surface_under_pointer()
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

const CONTINUOUS_PER_NOTCH: f32 = 10.0;
