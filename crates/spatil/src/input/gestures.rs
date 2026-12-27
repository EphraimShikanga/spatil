//! Touchpad gestures: routed once at begin to the world or the client under the pointer.

use cgmath::{InnerSpace, Vector3, Zero};
use smithay::delegate_pointer_gestures;
use smithay::input::pointer::{
    GestureHoldBeginEvent, GestureHoldEndEvent, GesturePinchBeginEvent, GesturePinchEndEvent,
    GesturePinchUpdateEvent, GestureSwipeBeginEvent, GestureSwipeEndEvent, GestureSwipeUpdateEvent,
};
use smithay::utils::{Logical, Point, SERIAL_COUNTER};
use spatil_world::switching::Owner;

use crate::input::raycast::raycast_entity;
use crate::scene::components::Velocity;
use crate::state::SpatilState;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GestureKind {
    Swipe,
    Pinch,
    Hold,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct RouteInput {
    pub fingers: u32,
    pub enabled: bool,
    pub locked: bool,
    pub over_hud: bool,
    pub constrained: bool,
    pub modal: bool,
    pub over_window: bool,
    pub world_modifier: bool,
    pub momentum: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Route {
    Forward,
    Drop,
    Sidestep,
    FourFinger,
    Pinch,
    StopMomentum,
}

pub fn route(kind: GestureKind, i: &RouteInput) -> Route {
    use GestureKind::*;
    // Locked, pointer focus is a lock surface or nothing: smithay delivers or drops.
    if i.locked {
        return Route::Forward;
    }
    if i.over_hud {
        return Route::Drop;
    }
    if !i.enabled || i.constrained {
        return Route::Forward;
    }
    let moves_world = matches!((kind, i.fingers), (Swipe, 3) | (Pinch, 2) | (Hold, _));
    if i.modal && moves_world {
        return Route::Forward;
    }
    match (kind, i.fingers) {
        (Swipe, 3) => Route::Sidestep,
        (Swipe, 4) => Route::FourFinger,
        (Pinch, 2) if i.over_window && !i.world_modifier => Route::Forward,
        (Pinch, 2) => Route::Pinch,
        (Hold, _) if i.momentum => Route::StopMomentum,
        _ => Route::Forward,
    }
}

/// Travel before a 4-finger swipe picks its axis, and before it opens a switch.
pub const AXIS_THRESHOLD: f64 = 40.0;
/// Further travel per switch step.
pub const STEP_TRAVEL: f64 = 160.0;
/// The window a release velocity is averaged over.
pub const RELEASE_WINDOW_MS: u32 = 50;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SwipeAxis {
    Horizontal,
    Vertical,
}

pub fn axis_lock(travel: (f64, f64)) -> Option<SwipeAxis> {
    let (x, y) = travel;
    if (x * x + y * y).sqrt() <= AXIS_THRESHOLD {
        return None;
    }
    Some(if x.abs() >= y.abs() { SwipeAxis::Horizontal } else { SwipeAxis::Vertical })
}

/// Signed steps the switch should have taken for horizontal travel `x`; left is forward.
pub fn switch_target(x: f64) -> i32 {
    if x.abs() <= AXIS_THRESHOLD {
        return 0;
    }
    let steps = 1 + ((x.abs() - AXIS_THRESHOLD) / STEP_TRAVEL).floor() as i32;
    if x < 0.0 { steps } else { -steps }
}

/// World units one screen pixel spans at `depth` along the view.
pub fn units_per_pixel(depth: f32, fovy_degrees: f32, screen_height: f32) -> f32 {
    2.0 * depth.max(0.05) * (fovy_degrees * 0.5).to_radians().tan() / screen_height.max(1.0)
}

/// How far ahead, in world units, a spread from `last_scale` to `scale` steps from `depth` away:
/// twice the gap halves what is left to walk.
pub fn pinch_step(last_scale: f64, scale: f64, depth: f32) -> f32 {
    if last_scale <= 0.0 || scale <= 0.0 {
        return 0.0;
    }
    (scale / last_scale).log2() as f32 * depth / 2.0
}

enum World {
    None,
    Sidestep { units: f32 },
    FourFinger { travel: (f64, f64), axis: Option<SwipeAxis>, done: i32, opened: bool },
    Pinch { last_scale: f64 },
}

pub struct GestureSession {
    kind: GestureKind,
    route: Route,
    world: World,
}

impl SpatilState {
    /// World units per screen pixel at the depth of what is under `location`, up to a few
    /// windows away: a swipe over a far floor still takes a sensible step.
    pub(crate) fn pan_units(&self, location: Point<f64, Logical>) -> f32 {
        let reach = self.wgpu_state.working_distance();
        let depth = self.contact_at(location).map_or(reach, |c| c.depth).min(3.0 * reach);
        units_per_pixel(depth, self.wgpu_state.eye.fovy, self.primary_size().1 as f32)
    }

    /// The gesture in progress, for bug bundles.
    pub fn gesture_report(&self) -> serde_json::Value {
        let session = self.gesture.as_ref().map(|g| {
            let world = match &g.world {
                World::None => "none",
                World::Sidestep { .. } => "sidestep",
                World::FourFinger { .. } => "four_finger",
                World::Pinch { .. } => "pinch",
            };
            serde_json::json!({ "kind": format!("{:?}", g.kind), "route": format!("{:?}", g.route), "world": world })
        });
        serde_json::json!({ "active": session, "momentum": self.momentum_in_flight() })
    }

    pub(crate) fn momentum_in_flight(&self) -> bool {
        self.world.query::<&Velocity>().iter().any(|(_, v)| v.linear.magnitude2() > 0.0)
    }

    pub(crate) fn stop_momentum(&mut self) {
        for (_, velocity) in self.world.query_mut::<&mut Velocity>() {
            velocity.linear = Vector3::zero();
        }
    }

    /// Reports bad `[input.gestures]` values when they are loaded.
    pub fn load_gesture_config(&self, gestures: &spatil_config::Gestures, initial: bool) {
        if !initial && *gestures == self.config.input.gestures {
            return;
        }
        for error in gestures.speeds().1 {
            tracing::warn!("{error}");
        }
    }

    fn gesture_speeds(&self) -> (f32, f32) {
        self.config.input.gestures.speeds().0
    }

    pub fn gesture_begin(&mut self, kind: GestureKind, fingers: u32) {
        if self.wake_gate(crate::input::wake::WakeInput::GestureBegin) {
            return;
        }
        self.note_input();
        let location = self.pointer_location;
        let input = RouteInput {
            fingers,
            enabled: self.config.input.gestures.enabled,
            locked: self.session_locked(),
            over_hud: self.cursor.hud_hover,
            constrained: self.pointer_constraint.is_some(),
            modal: self.world_is_modal(),
            over_window: self.layer_surface_under(location).is_some() || raycast_entity(self, location).is_some(),
            world_modifier: self.world_modifier_held(),
            momentum: self.momentum_in_flight(),
        };
        let route = route(kind, &input);
        let world = match route {
            Route::Sidestep => World::Sidestep { units: self.pan_units(location) },
            Route::FourFinger => World::FourFinger { travel: (0.0, 0.0), axis: None, done: 0, opened: false },
            Route::Pinch => World::Pinch { last_scale: 1.0 },
            _ => World::None,
        };
        if route == Route::StopMomentum {
            self.stop_momentum();
        }
        self.gesture = Some(GestureSession { kind, route, world });
        if route != Route::Forward {
            return;
        }
        let Some(pointer) = self.seat.get_pointer() else {
            return;
        };
        let (serial, time) = (SERIAL_COUNTER.next_serial(), self.input_time());
        match kind {
            GestureKind::Swipe => pointer.gesture_swipe_begin(self, &GestureSwipeBeginEvent { serial, time, fingers }),
            GestureKind::Pinch => pointer.gesture_pinch_begin(self, &GesturePinchBeginEvent { serial, time, fingers }),
            GestureKind::Hold => pointer.gesture_hold_begin(self, &GestureHoldBeginEvent { serial, time, fingers }),
        }
    }

    fn gesture_route(&self, kind: GestureKind) -> Option<Route> {
        self.gesture.as_ref().filter(|g| g.kind == kind).map(|g| g.route)
    }

    pub fn gesture_swipe_update(&mut self, delta: Point<f64, Logical>) {
        if self.wake_gate(crate::input::wake::WakeInput::GestureMore { end: false }) {
            return;
        }
        match self.gesture_route(GestureKind::Swipe) {
            Some(Route::Forward) => {
                if let Some(pointer) = self.seat.get_pointer() {
                    let time = self.input_time();
                    pointer.gesture_swipe_update(self, &GestureSwipeUpdateEvent { time, delta });
                }
            }
            Some(Route::Sidestep) if !self.session_locked() => self.gesture_sidestep(delta),
            Some(Route::FourFinger) if !self.session_locked() => self.gesture_four_finger(delta),
            _ => {}
        }
    }

    /// The world follows the fingers sideways.
    fn gesture_sidestep(&mut self, delta: Point<f64, Logical>) {
        let (speed, _) = self.gesture_speeds();
        if let Some(GestureSession { world: World::Sidestep { units }, .. }) = &self.gesture {
            let right = -delta.x as f32 * units * speed;
            self.walk_by(0.0, right);
        }
    }

    fn gesture_four_finger(&mut self, delta: Point<f64, Logical>) {
        let open = self.switching.is_some();
        let Some(GestureSession { world: World::FourFinger { travel, axis, done, opened }, .. }) = self.gesture.as_mut()
        else {
            return;
        };
        travel.0 += delta.x;
        travel.1 += delta.y;
        if axis.is_none() {
            *axis = axis_lock(*travel);
        }
        // Escape or the lock ended the switch under the fingers: it stays ended.
        if *axis != Some(SwipeAxis::Horizontal) || (*opened && !open) {
            return;
        }
        let steps = switch_target(travel.0) - *done;
        if steps == 0 {
            return;
        }
        *done += steps;
        *opened = true;
        for _ in 0..steps.abs() {
            self.switch_step(steps > 0, Owner::Gesture);
        }
    }

    pub fn gesture_pinch_update(&mut self, delta: Point<f64, Logical>, scale: f64, rotation: f64) {
        if self.wake_gate(crate::input::wake::WakeInput::GestureMore { end: false }) {
            return;
        }
        match self.gesture_route(GestureKind::Pinch) {
            Some(Route::Forward) => {
                if let Some(pointer) = self.seat.get_pointer() {
                    let time = self.input_time();
                    pointer.gesture_pinch_update(self, &GesturePinchUpdateEvent { time, delta, scale, rotation });
                }
            }
            Some(Route::Pinch) if !self.session_locked() => {
                let (_, pinch_speed) = self.gesture_speeds();
                let depth = self.wgpu_state.working_distance();
                let Some(GestureSession { world: World::Pinch { last_scale }, .. }) = self.gesture.as_mut() else {
                    return;
                };
                let step = pinch_step(*last_scale, scale, depth) * pinch_speed;
                *last_scale = scale;
                if step.is_finite() && step != 0.0 {
                    self.walk_by(step, 0.0);
                }
            }
            _ => {}
        }
    }

    pub fn gesture_command(&mut self, what: &str, args: &[f32]) -> bool {
        match (what, args) {
            ("swipe begin", [fingers]) => self.gesture_begin(GestureKind::Swipe, *fingers as u32),
            ("pinch begin", [fingers]) => self.gesture_begin(GestureKind::Pinch, *fingers as u32),
            ("swipe by", [dx, dy]) => self.gesture_swipe_update((*dx as f64, *dy as f64).into()),
            ("pinch to", [scale]) => self.gesture_pinch_update(Point::default(), *scale as f64, 0.0),
            ("swipe end", []) => self.gesture_end(GestureKind::Swipe, false),
            ("pinch end", []) => self.gesture_end(GestureKind::Pinch, false),
            _ => return false,
        }
        true
    }

    pub fn gesture_end(&mut self, kind: GestureKind, cancelled: bool) {
        if self.wake_gate(crate::input::wake::WakeInput::GestureMore { end: true }) {
            return;
        }
        let Some(session) = self.gesture.take_if(|g| g.kind == kind) else {
            return;
        };
        match session.route {
            Route::Forward => {
                let Some(pointer) = self.seat.get_pointer() else {
                    return;
                };
                let (serial, time) = (SERIAL_COUNTER.next_serial(), self.input_time());
                match kind {
                    GestureKind::Swipe => {
                        pointer.gesture_swipe_end(self, &GestureSwipeEndEvent { serial, time, cancelled })
                    }
                    GestureKind::Pinch => {
                        pointer.gesture_pinch_end(self, &GesturePinchEndEvent { serial, time, cancelled })
                    }
                    GestureKind::Hold => pointer.gesture_hold_end(self, &GestureHoldEndEvent { serial, time, cancelled }),
                }
            }
            Route::FourFinger => self.switch_gesture_ended(cancelled),
            _ => {}
        }
    }
}

delegate_pointer_gestures!(SpatilState);

#[cfg(test)]
#[path = "../tests/input/gestures.rs"]
mod tests;
