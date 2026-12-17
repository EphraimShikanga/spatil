//! The touchscreen: each touch point owned by what it landed on, on both backends.

use std::collections::HashMap;

use cgmath::{InnerSpace, Vector3};
use hecs::Entity;
use smithay::backend::input::{ButtonState, TouchSlot};
use smithay::input::touch::{
    DownEvent, GrabStartData, MotionEvent, OrientationEvent, ShapeEvent, TouchGrab, TouchInnerHandle, UpEvent,
};
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{Logical, Point, SERIAL_COUNTER, Serial};
use smithay::wayland::shell::xdg::ToplevelSurface;

use crate::input::drag::{BTN_LEFT, TAP_SLOP};
use crate::input::gestures::{pan_delta, pinch_steps, release_velocity, PanSample};
use crate::input::raycast::{raycast_entity, surface_point};
use crate::state::SpatilState;

#[derive(Debug, Clone, PartialEq)]
enum Owner {
    /// A client surface; `plane` is the entity whose plane motion is cast onto (none for
    /// layer and lock surfaces, which are flat in screen space).
    Client { surface: WlSurface, origin: Point<f64, Logical>, plane: Option<Entity> },
    /// Drives the pointer over Familiar's HUD.
    Hud,
    World,
    /// Drives a client's move or resize.
    WindowGrab,
    Ignored,
}

impl Owner {
    fn name(&self) -> &'static str {
        match self {
            Owner::Client { .. } => "client",
            Owner::Hud => "hud",
            Owner::World => "world",
            Owner::WindowGrab => "window_grab",
            Owner::Ignored => "ignored",
        }
    }
}

#[derive(Debug, Clone)]
struct TouchPoint {
    at: Point<f64, Logical>,
    owner: Owner,
}

#[derive(Default)]
pub struct TouchRuntime {
    points: HashMap<TouchSlot, TouchPoint>,
    hud: Option<TouchSlot>,
    world: Option<WorldTouch>,
}

/// Fingers on empty world move the camera like the touchpad's pan and pinch, at the
/// fingers' own scale (the world follows them; a spread to twice the gap halves the
/// distance to the pivot).
struct WorldTouch {
    /// In landing order; the first two drive the camera.
    fingers: Vec<(TouchSlot, Point<f64, Logical>)>,
    /// Modal: the fingers do nothing but a tap.
    frozen: bool,
    units: f32,
    pivot: Vector3<f32>,
    last: Option<Pair>,
    samples: Vec<PanSample>,
    last_ms: u32,
    /// The first finger's landing point while it is still a tap.
    tap: Option<Point<f64, Logical>>,
}

/// Two fingers as a midpoint, the gap between them and the angle of the line through them.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pair {
    pub mid: Point<f64, Logical>,
    pub gap: f64,
    /// Degrees, clockwise on screen.
    pub angle: f64,
}

pub fn pair(a: Point<f64, Logical>, b: Point<f64, Logical>) -> Pair {
    let (dx, dy) = (b.x - a.x, b.y - a.y);
    Pair {
        mid: ((a.x + b.x) / 2.0, (a.y + b.y) / 2.0).into(),
        gap: (dx * dx + dy * dy).sqrt(),
        angle: dy.atan2(dx).to_degrees(),
    }
}

/// The turn from `from` to `to`, the short way round, in degrees.
pub fn twist(from: f64, to: f64) -> f64 {
    (to - from + 540.0).rem_euclid(360.0) - 180.0
}

/// smithay's default touch grab sends every later finger to the first finger's surface;
/// here each finger keeps its own, and the first down's serial still names the grab.
struct TouchPoints {
    start: GrabStartData<SpatilState>,
    points: usize,
}

type TouchFocus = Option<(WlSurface, Point<f64, Logical>)>;

fn per_finger_down(
    grab: &mut dyn TouchGrab<SpatilState>,
    data: &mut SpatilState,
    handle: &mut TouchInnerHandle<'_, SpatilState>,
    focus: TouchFocus,
    event: &DownEvent,
    seq: Serial,
) {
    handle.down(data, focus.clone(), event, seq);
    let start = GrabStartData { focus, slot: event.slot, location: event.location };
    handle.set_grab(grab, data, event.serial, TouchPoints { start, points: 1 });
}

pub fn default_touch_grab() -> Box<dyn TouchGrab<SpatilState>> {
    Box::new(TouchIdle)
}

struct TouchIdle;

impl TouchGrab<SpatilState> for TouchIdle {
    fn down(&mut self, data: &mut SpatilState, handle: &mut TouchInnerHandle<'_, SpatilState>, focus: TouchFocus, event: &DownEvent, seq: Serial) {
        per_finger_down(self, data, handle, focus, event, seq);
    }
    fn up(&mut self, data: &mut SpatilState, handle: &mut TouchInnerHandle<'_, SpatilState>, event: &UpEvent, seq: Serial) {
        handle.up(data, event, seq);
    }
    fn motion(&mut self, data: &mut SpatilState, handle: &mut TouchInnerHandle<'_, SpatilState>, focus: TouchFocus, event: &MotionEvent, seq: Serial) {
        handle.motion(data, focus, event, seq);
    }
    fn frame(&mut self, data: &mut SpatilState, handle: &mut TouchInnerHandle<'_, SpatilState>, seq: Serial) {
        handle.frame(data, seq);
    }
    fn cancel(&mut self, data: &mut SpatilState, handle: &mut TouchInnerHandle<'_, SpatilState>, seq: Serial) {
        handle.cancel(data, seq);
    }
    fn shape(&mut self, data: &mut SpatilState, handle: &mut TouchInnerHandle<'_, SpatilState>, event: &ShapeEvent, seq: Serial) {
        handle.shape(data, event, seq);
    }
    fn orientation(&mut self, data: &mut SpatilState, handle: &mut TouchInnerHandle<'_, SpatilState>, event: &OrientationEvent, seq: Serial) {
        handle.orientation(data, event, seq);
    }
    fn start_data(&self) -> &GrabStartData<SpatilState> {
        unreachable!("the idle grab is never active")
    }
    fn unset(&mut self, _data: &mut SpatilState) {}
}

impl TouchGrab<SpatilState> for TouchPoints {
    fn down(&mut self, data: &mut SpatilState, handle: &mut TouchInnerHandle<'_, SpatilState>, focus: TouchFocus, event: &DownEvent, seq: Serial) {
        handle.down(data, focus, event, seq);
        self.points += 1;
    }
    fn up(&mut self, data: &mut SpatilState, handle: &mut TouchInnerHandle<'_, SpatilState>, event: &UpEvent, seq: Serial) {
        handle.up(data, event, seq);
        self.points = self.points.saturating_sub(1);
        if self.points == 0 {
            handle.unset_grab(self, data);
        }
    }
    fn motion(&mut self, data: &mut SpatilState, handle: &mut TouchInnerHandle<'_, SpatilState>, focus: TouchFocus, event: &MotionEvent, seq: Serial) {
        handle.motion(data, focus, event, seq);
    }
    fn frame(&mut self, data: &mut SpatilState, handle: &mut TouchInnerHandle<'_, SpatilState>, seq: Serial) {
        handle.frame(data, seq);
    }
    fn cancel(&mut self, data: &mut SpatilState, handle: &mut TouchInnerHandle<'_, SpatilState>, seq: Serial) {
        handle.cancel(data, seq);
        handle.unset_grab(self, data);
    }
    fn shape(&mut self, data: &mut SpatilState, handle: &mut TouchInnerHandle<'_, SpatilState>, event: &ShapeEvent, seq: Serial) {
        handle.shape(data, event, seq);
    }
    fn orientation(&mut self, data: &mut SpatilState, handle: &mut TouchInnerHandle<'_, SpatilState>, event: &OrientationEvent, seq: Serial) {
        handle.orientation(data, event, seq);
    }
    fn start_data(&self) -> &GrabStartData<SpatilState> {
        &self.start
    }
    fn unset(&mut self, _data: &mut SpatilState) {}
}

/// A client's move or resize, driven by the finger that asked for it.
struct WindowTouchGrab {
    start: GrabStartData<SpatilState>,
}

impl TouchGrab<SpatilState> for WindowTouchGrab {
    fn down(&mut self, data: &mut SpatilState, handle: &mut TouchInnerHandle<'_, SpatilState>, focus: TouchFocus, event: &DownEvent, seq: Serial) {
        handle.down(data, focus, event, seq);
    }
    fn up(&mut self, data: &mut SpatilState, handle: &mut TouchInnerHandle<'_, SpatilState>, event: &UpEvent, seq: Serial) {
        handle.up(data, event, seq);
        if event.slot == self.start.slot {
            handle.unset_grab(self, data);
        }
    }
    fn motion(&mut self, data: &mut SpatilState, handle: &mut TouchInnerHandle<'_, SpatilState>, focus: TouchFocus, event: &MotionEvent, seq: Serial) {
        if event.slot != self.start.slot {
            handle.motion(data, focus, event, seq);
            return;
        }
        // The grabbing finger's motion arrives in screen space (see `dispatch_touch_motion`).
        if !data.update_drag(event.location) {
            data.update_resize(event.location);
        }
    }
    fn frame(&mut self, data: &mut SpatilState, handle: &mut TouchInnerHandle<'_, SpatilState>, seq: Serial) {
        handle.frame(data, seq);
    }
    fn cancel(&mut self, data: &mut SpatilState, handle: &mut TouchInnerHandle<'_, SpatilState>, seq: Serial) {
        handle.cancel(data, seq);
        handle.unset_grab(self, data);
    }
    fn shape(&mut self, data: &mut SpatilState, handle: &mut TouchInnerHandle<'_, SpatilState>, event: &ShapeEvent, seq: Serial) {
        handle.shape(data, event, seq);
    }
    fn orientation(&mut self, data: &mut SpatilState, handle: &mut TouchInnerHandle<'_, SpatilState>, event: &OrientationEvent, seq: Serial) {
        handle.orientation(data, event, seq);
    }
    fn start_data(&self) -> &GrabStartData<SpatilState> {
        &self.start
    }
    // Runs inside the touch handle's lock: nothing reached from here may touch it.
    fn unset(&mut self, data: &mut SpatilState) {
        data.end_window_grab();
    }
}

impl SpatilState {
    /// winit's touches are in window pixels, the space its cursor uses; it has no frames.
    pub fn handle_touch(&mut self, touch: winit::event::Touch) {
        let slot = TouchSlot::from(Some(touch.id as u32));
        let at: Point<f64, Logical> = (touch.location.x, touch.location.y).into();
        match touch.phase {
            winit::event::TouchPhase::Started => self.dispatch_touch_down(slot, at),
            winit::event::TouchPhase::Moved => self.dispatch_touch_motion(slot, at),
            winit::event::TouchPhase::Ended => self.dispatch_touch_up(slot),
            winit::event::TouchPhase::Cancelled => self.dispatch_touch_cancel(),
        }
        self.dispatch_touch_frame();
    }

    /// Familiar's HUD at `point`, where a touch acts as the pointer.
    fn hud_at(&self, point: Point<f64, Logical>) -> bool {
        self.menu_is_open()
            || self.orb_contains(point)
            || self.card_contains(point)
            || self.banner_contains(point)
            || self.crown_contains(point)
            || self.level_contains(point)
            || self.module_at(point).is_some()
    }

    fn touch_route(&mut self, at: Point<f64, Logical>, serial: Serial) -> Owner {
        if self.session_locked() {
            return match self.lock_surface_under_pointer() {
                Some(surface) => Owner::Client { surface, origin: (0.0, 0.0).into(), plane: None },
                None => Owner::Ignored,
            };
        }
        if self.hud_at(at) {
            return if self.touch.hud.is_none() { Owner::Hud } else { Owner::Ignored };
        }
        if let Some((surface, local)) = self.layer_surface_under(at) {
            self.focus_at(at, serial);
            return Owner::Client { surface, origin: at - local, plane: None };
        }
        if let Some(hit) = raycast_entity(self, at) {
            // A touch on a minimized window brings it back rather than reaching the app.
            if self.restore_window(self.window_entity(hit.entity)) {
                return Owner::Ignored;
            }
            self.focus_at(at, serial);
            return Owner::Client { surface: hit.surface, origin: at - hit.local_point, plane: Some(hit.entity) };
        }
        Owner::World
    }

    pub fn dispatch_touch_down(&mut self, slot: TouchSlot, at: Point<f64, Logical>) {
        self.note_input();
        self.cursor.touched = true;
        let serial = SERIAL_COUNTER.next_serial();
        if !self.session_locked() && self.momentum_in_flight() {
            self.stop_momentum();
        }
        let owner = self.touch_route(at, serial);
        self.touch.points.insert(slot, TouchPoint { at, owner: owner.clone() });
        match owner {
            Owner::World => self.world_touch_down(slot, at),
            Owner::Hud => {
                self.touch.hud = Some(slot);
                self.dispatch_pointer_motion_absolute(at.x, at.y);
                self.dispatch_pointer_button(BTN_LEFT, ButtonState::Pressed);
            }
            Owner::Client { surface, origin, .. } => {
                let Some(touch) = self.seat.get_touch() else {
                    return;
                };
                let time = self.input_time();
                touch.down(self, Some((surface, origin)), &DownEvent { slot, location: at, serial, time });
            }
            _ => {}
        }
    }

    pub fn dispatch_touch_motion(&mut self, slot: TouchSlot, at: Point<f64, Logical>) {
        self.note_input();
        let Some(point) = self.touch.points.get_mut(&slot) else {
            return;
        };
        point.at = at;
        let owner = point.owner.clone();
        let location = match owner {
            Owner::Hud => {
                self.dispatch_pointer_motion_absolute(at.x, at.y);
                return;
            }
            Owner::World => {
                self.world_touch_motion(slot, at);
                return;
            }
            Owner::Ignored => return,
            Owner::WindowGrab => at,
            Owner::Client { origin, plane: Some(entity), .. } => {
                // smithay subtracts the origin it was given at down; add the plane point back.
                match surface_point(self, entity, at) {
                    Some(local) => origin + local,
                    None => return,
                }
            }
            Owner::Client { plane: None, .. } => at,
        };
        if let Some(touch) = self.seat.get_touch() {
            let time = self.input_time();
            touch.motion(self, None, &MotionEvent { slot, location, time });
        }
    }

    pub fn dispatch_touch_up(&mut self, slot: TouchSlot) {
        self.note_input();
        let Some(point) = self.touch.points.remove(&slot) else {
            return;
        };
        match point.owner {
            Owner::Hud => {
                self.touch.hud = None;
                self.dispatch_pointer_button(BTN_LEFT, ButtonState::Released);
            }
            Owner::Client { .. } | Owner::WindowGrab => {
                if let Some(touch) = self.seat.get_touch() {
                    let (serial, time) = (SERIAL_COUNTER.next_serial(), self.input_time());
                    touch.up(self, &UpEvent { slot, serial, time });
                }
            }
            Owner::World => self.world_touch_up(slot, false),
            Owner::Ignored => {}
        }
    }

    pub fn dispatch_touch_cancel(&mut self) {
        self.note_input();
        if self.touch.hud.take().is_some() {
            self.dispatch_pointer_button(BTN_LEFT, ButtonState::Released);
        }
        self.touch.points.clear();
        self.touch.world = None;
        if let Some(touch) = self.seat.get_touch() {
            touch.cancel(self);
        }
    }

    pub fn dispatch_touch_frame(&mut self) {
        if let Some(touch) = self.seat.get_touch() {
            touch.frame(self);
        }
    }

    /// A client's move or resize named a touch-down serial: the finger's slot and the grab's
    /// start, when that touch is on `toplevel`.
    pub fn client_touch_grab_start(
        &self,
        toplevel: &ToplevelSurface,
        serial: Serial,
    ) -> Option<GrabStartData<SpatilState>> {
        let touch = self.seat.get_touch()?;
        if !touch.has_grab(serial) {
            return None;
        }
        let start = touch.grab_start_data()?;
        let (focus, _) = start.focus.as_ref()?;
        let root = self.root_surface(focus);
        if !crate::handlers::compositor::tree_contains(toplevel.wl_surface(), &root) {
            return None;
        }
        self.touch.points.contains_key(&start.slot).then_some(start)
    }

    /// Where the finger of a touch grab is now.
    pub fn touch_grab_point(&self, start: &GrabStartData<SpatilState>) -> Point<f64, Logical> {
        self.touch.points.get(&start.slot).map_or(start.location, |p| p.at)
    }

    pub fn install_window_touch_grab(&mut self, start: GrabStartData<SpatilState>, serial: Serial) {
        if let Some(point) = self.touch.points.get_mut(&start.slot) {
            point.owner = Owner::WindowGrab;
        }
        if let Some(touch) = self.seat.get_touch() {
            touch.set_grab(self, WindowTouchGrab { start }, serial);
        }
    }

    pub fn touch_command(&mut self, phase: &str, args: &[f32]) -> bool {
        let slot = TouchSlot::from(args.first().map(|s| *s as u32));
        let at = || -> Option<Point<f64, Logical>> { Some((*args.get(1)? as f64, *args.get(2)? as f64).into()) };
        match phase {
            "down" => self.dispatch_touch_down(slot, match at() { Some(p) => p, None => return false }),
            "motion" => self.dispatch_touch_motion(slot, match at() { Some(p) => p, None => return false }),
            "up" => self.dispatch_touch_up(slot),
            "cancel" => self.dispatch_touch_cancel(),
            _ => return false,
        }
        self.dispatch_touch_frame();
        true
    }

    pub fn touch_report(&self) -> serde_json::Value {
        let points: Vec<_> = self
            .touch
            .points
            .iter()
            .map(|(slot, p)| serde_json::json!({ "slot": i32::from(*slot), "at": [p.at.x, p.at.y], "owner": p.owner.name() }))
            .collect();
        serde_json::json!({
            "world_fingers": self.touch.world.as_ref().map_or(0, |w| w.fingers.len()),
            "points": points,
            "hud": self.touch.hud.map(i32::from),
            "cursor_touched": self.cursor.touched,
        })
    }
}

impl WorldTouch {
    fn centre(&self) -> Option<Pair> {
        match self.fingers.as_slice() {
            [] => None,
            [(_, a)] => Some(Pair { mid: *a, gap: 0.0, angle: 0.0 }),
            [(_, a), (_, b), ..] => Some(pair(*a, *b)),
        }
    }
}

impl SpatilState {
    fn world_touch_down(&mut self, slot: TouchSlot, at: Point<f64, Logical>) {
        let frozen = self.world_is_modal();
        let now = self.input_time();
        let world = self.touch.world.get_or_insert_with(|| WorldTouch {
            fingers: Vec::new(),
            frozen,
            units: 0.0,
            pivot: Vector3::new(0.0, 0.0, 0.0),
            last: None,
            samples: Vec::new(),
            last_ms: now,
            tap: Some(at),
        });
        if !world.fingers.is_empty() {
            world.tap = None;
        }
        world.fingers.push((slot, at));
        self.rebase_world_touch();
    }

    /// A finger came or went: the camera holds still, and the next motion measures from here.
    fn rebase_world_touch(&mut self) {
        let Some(centre) = self.touch.world.as_ref().and_then(WorldTouch::centre) else {
            return;
        };
        let units = self.pan_units(centre.mid);
        let pivot = self.world_anchor(centre.mid);
        if let Some(world) = &mut self.touch.world {
            world.units = units;
            world.pivot = pivot;
            world.last = Some(centre);
        }
    }

    fn world_touch_motion(&mut self, slot: TouchSlot, at: Point<f64, Logical>) {
        let locked = self.session_locked();
        let now = self.input_time();
        let zoom_speed = self.config.input.zoom_speed.clamp(0.01, 0.9);
        let (right, up) = self.wgpu_state.camera.screen_axes();
        let Some(world) = &mut self.touch.world else {
            return;
        };
        let Some(finger) = world.fingers.iter_mut().find(|(s, _)| *s == slot) else {
            return;
        };
        finger.1 = at;
        if let Some(start) = world.tap {
            let (dx, dy) = (at.x - start.x, at.y - start.y);
            if dx * dx + dy * dy > TAP_SLOP * TAP_SLOP {
                world.tap = None;
            }
        }
        if world.frozen || locked {
            return;
        }
        let (Some(now_pair), Some(last)) = (world.centre(), world.last) else {
            return;
        };
        world.last = Some(now_pair);
        let moved = pan_delta((now_pair.mid.x - last.mid.x, now_pair.mid.y - last.mid.y), right, up, world.units, 1.0);
        world.samples.push((world.last_ms, now, moved));
        if world.samples.len() > 64 {
            world.samples.drain(..32);
        }
        world.last_ms = now;
        let two = world.fingers.len() >= 2;
        let pivot = world.pivot;
        let controller = &mut self.wgpu_state.camera_controller;
        controller.pan_by(moved);
        if two {
            let steps = pinch_steps(last.gap, now_pair.gap, 1.0, zoom_speed);
            // The pan kept the pivot under the midpoint, so zooming toward it keeps it there.
            if steps.is_finite() && steps != 0.0 {
                controller.zoom_toward(pivot, steps, zoom_speed);
            }
            controller.orbit(twist(last.angle, now_pair.angle) as f32, 0.0);
        }
    }

    fn world_touch_up(&mut self, slot: TouchSlot, cancelled: bool) {
        let Some(world) = &mut self.touch.world else {
            return;
        };
        world.fingers.retain(|(s, _)| *s != slot);
        if !world.fingers.is_empty() {
            self.rebase_world_touch();
            return;
        }
        let world = self.touch.world.take().expect("checked above");
        if cancelled || self.session_locked() {
            return;
        }
        if let Some(at) = world.tap {
            // A tap does what a click there does.
            self.dispatch_pointer_motion_absolute(at.x, at.y);
            self.dispatch_pointer_button(BTN_LEFT, ButtonState::Pressed);
            self.dispatch_pointer_button(BTN_LEFT, ButtonState::Released);
            return;
        }
        if world.frozen {
            return;
        }
        let velocity = release_velocity(&world.samples, self.input_time());
        if self.config.animation.enabled && velocity.magnitude2() > 0.0 {
            self.wgpu_state.camera_controller.glide(velocity);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(x: f64, y: f64) -> Point<f64, Logical> {
        (x, y).into()
    }

    #[test]
    fn two_fingers_give_their_midpoint_gap_and_angle() {
        let two = pair(p(100.0, 100.0), p(200.0, 100.0));
        assert_eq!(two.mid, p(150.0, 100.0));
        assert!((two.gap - 100.0).abs() < 1e-9);
        assert!(two.angle.abs() < 1e-9);
        // Screen y grows downward, so turning the line clockwise raises its angle.
        let turned = pair(p(100.0, 100.0), p(100.0, 200.0));
        assert!((turned.angle - 90.0).abs() < 1e-9);
    }

    #[test]
    fn a_twist_takes_the_short_way_round() {
        assert!((twist(10.0, 30.0) - 20.0).abs() < 1e-9);
        assert!((twist(170.0, -170.0) - 20.0).abs() < 1e-9);
        assert!((twist(-170.0, 170.0) + 20.0).abs() < 1e-9);
    }

    #[test]
    fn spreading_to_twice_the_gap_zooms_like_the_touchpad_pinch_at_scale_two() {
        let (before, after) = (pair(p(0.0, 0.0), p(100.0, 0.0)), pair(p(-50.0, 0.0), p(150.0, 0.0)));
        let fingers = pinch_steps(before.gap, after.gap, 1.0, 0.1);
        let touchpad = pinch_steps(1.0, 2.0, 1.0, 0.1);
        assert!((fingers - touchpad).abs() < 1e-5);
        assert!(fingers > 0.0, "spreading moves in");
        assert_eq!(before.mid, after.mid, "a symmetric spread does not pan");
    }
}
