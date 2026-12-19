//! Touchpad gestures: routed once at begin to the world or the client under the pointer.

use cgmath::{EuclideanSpace, InnerSpace, Vector3, Zero};
use smithay::delegate_pointer_gestures;
use smithay::input::pointer::{
    GestureHoldBeginEvent, GestureHoldEndEvent, GesturePinchBeginEvent, GesturePinchEndEvent,
    GesturePinchUpdateEvent, GestureSwipeBeginEvent, GestureSwipeEndEvent, GestureSwipeUpdateEvent,
};
use smithay::utils::{Logical, Point, SERIAL_COUNTER};
use spatil_config::SceneMode;

use crate::input::raycast::{self, raycast_entity};
use crate::scene::components::Velocity;
use crate::state::SpatilState;
use crate::state::switching::Owner;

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
    Pan,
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
        (Swipe, 3) => Route::Pan,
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

/// The camera pan that keeps the world under fingers that moved `delta` screen pixels.
pub fn pan_delta(
    delta: (f64, f64),
    right: Vector3<f32>,
    up: Vector3<f32>,
    units: f32,
    speed: f32,
) -> Vector3<f32> {
    let (dx, dy) = (delta.0 as f32, delta.1 as f32);
    // Screen y grows downward; the camera moves against the fingers.
    -(right * dx - up * dy) * units * speed
}

/// One pan update: `(start ms, end ms, world delta)`.
pub type PanSample = (u32, u32, Vector3<f32>);

/// World units per second over the samples that lie within the window before `end_ms`.
pub fn release_velocity(samples: &[PanSample], end_ms: u32) -> Vector3<f32> {
    // By start time: a long update that only ends inside the window was mostly a pause.
    let recent: Vec<&PanSample> =
        samples.iter().filter(|s| s.0.saturating_add(RELEASE_WINDOW_MS) >= end_ms).collect();
    let (Some(first), Some(last)) = (recent.first(), recent.last()) else {
        return Vector3::zero();
    };
    let span = last.1.saturating_sub(first.0);
    if span == 0 {
        return Vector3::zero();
    }
    let moved: Vector3<f32> = recent.iter().map(|s| s.2).fold(Vector3::zero(), |a, b| a + b);
    moved / (span as f32 / 1000.0)
}

/// Zoom notches (for `zoom_toward`) that scale the distance to the pivot by
/// `(last_scale / scale)^pinch_speed`.
pub fn pinch_steps(last_scale: f64, scale: f64, pinch_speed: f32, zoom_speed: f32) -> f32 {
    if last_scale <= 0.0 || scale <= 0.0 {
        return 0.0;
    }
    let factor = ((last_scale / scale) as f32).powf(pinch_speed);
    let per_step = (1.0 - zoom_speed.clamp(0.01, 0.9)).ln();
    factor.ln() / per_step
}

enum World {
    None,
    Pan { units: f32, last_ms: u32, samples: Vec<PanSample> },
    FourFinger { travel: (f64, f64), axis: Option<SwipeAxis>, done: i32, opened: bool },
    Pinch { pivot: Vector3<f32>, last_scale: f64 },
}

pub struct GestureSession {
    kind: GestureKind,
    route: Route,
    world: World,
}

impl SpatilState {
    /// The world point a pan or pinch holds onto at `location`: the window there, else the
    /// Strata floor in front of the camera, else the focal plane.
    pub(crate) fn world_anchor(&self, location: Point<f64, Logical>) -> Vector3<f32> {
        if let Some(hit) = raycast_entity(self, location) {
            return hit.world_hit;
        }
        if self.wgpu_state.scene_mode == SceneMode::Strata {
            let floor = Vector3::new(0.0, self.wgpu_state.strata.grid_level, 0.0);
            if let Some(hit) = raycast::cursor_ray(self, location).and_then(|r| r.plane_hit(floor, Vector3::unit_y())) {
                return hit;
            }
        }
        self.cursor_on_focal_plane().unwrap_or_else(|| self.wgpu_state.camera.target.to_vec())
    }

    /// World units per screen pixel at the depth of the anchor under `location`.
    pub(crate) fn pan_units(&self, location: Point<f64, Logical>) -> f32 {
        let camera = &self.wgpu_state.camera;
        let depth = (self.world_anchor(location) - camera.eye.to_vec()).dot(camera.forward());
        units_per_pixel(depth, camera.fovy, self.wgpu_state.height as f32)
    }

    /// The gesture in progress, for bug bundles.
    pub fn gesture_report(&self) -> serde_json::Value {
        let session = self.gesture.as_ref().map(|g| {
            let world = match &g.world {
                World::None => "none",
                World::Pan { .. } => "pan",
                World::FourFinger { .. } => "four_finger",
                World::Pinch { .. } => "pinch",
            };
            serde_json::json!({ "kind": format!("{:?}", g.kind), "route": format!("{:?}", g.route), "world": world })
        });
        serde_json::json!({ "active": session, "momentum": self.momentum_in_flight() })
    }

    pub(crate) fn momentum_in_flight(&self) -> bool {
        self.wgpu_state.camera_controller.gliding()
            || self.world.query::<&Velocity>().iter().any(|(_, v)| v.linear.magnitude2() > 0.0)
    }

    pub(crate) fn stop_momentum(&mut self) {
        self.wgpu_state.camera_controller.stop_glide();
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

    pub fn gesture_begin(&mut self, kind: GestureKind, fingers: u32, time_ms: u32) {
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
            Route::Pan => World::Pan { units: self.pan_units(location), last_ms: time_ms, samples: Vec::new() },
            Route::FourFinger => World::FourFinger { travel: (0.0, 0.0), axis: None, done: 0, opened: false },
            Route::Pinch => World::Pinch { pivot: self.world_anchor(location), last_scale: 1.0 },
            _ => World::None,
        };
        if route == Route::StopMomentum {
            self.stop_momentum();
        }
        if matches!(route, Route::Pan | Route::Pinch) {
            self.wgpu_state.camera_controller.stop_glide();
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

    pub fn gesture_swipe_update(&mut self, delta: Point<f64, Logical>, time_ms: u32) {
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
            Some(Route::Pan) if !self.session_locked() => self.gesture_pan(delta, time_ms),
            Some(Route::FourFinger) if !self.session_locked() => self.gesture_four_finger(delta),
            _ => {}
        }
    }

    fn gesture_pan(&mut self, delta: Point<f64, Logical>, time_ms: u32) {
        let (pan_speed, _) = self.gesture_speeds();
        let (right, up) = self.wgpu_state.camera.screen_axes();
        let Some(GestureSession { world: World::Pan { units, last_ms, samples }, .. }) = self.gesture.as_mut() else {
            return;
        };
        let moved = pan_delta((delta.x, delta.y), right, up, *units, pan_speed);
        samples.push((*last_ms, time_ms, moved));
        // Only the last moments decide the release speed.
        if samples.len() > 64 {
            samples.drain(..32);
        }
        *last_ms = time_ms;
        self.wgpu_state.camera_controller.pan_by(moved);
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
                let zoom_speed = self.config.input.zoom_speed;
                let Some(GestureSession { world: World::Pinch { pivot, last_scale }, .. }) = self.gesture.as_mut() else {
                    return;
                };
                let steps = pinch_steps(*last_scale, scale, pinch_speed, zoom_speed);
                *last_scale = scale;
                let pivot = *pivot;
                let controller = &mut self.wgpu_state.camera_controller;
                if steps.is_finite() && steps != 0.0 {
                    controller.zoom_toward(pivot, steps, zoom_speed.clamp(0.01, 0.9));
                }
                // Clockwise fingers turn the world clockwise seen from above.
                controller.orbit(rotation as f32, 0.0);
            }
            _ => {}
        }
    }

    pub fn gesture_end(&mut self, kind: GestureKind, cancelled: bool, time_ms: u32) {
        if self.wake_gate(crate::input::wake::WakeInput::GestureMore { end: true }) {
            return;
        }
        let Some(session) = self.gesture.take_if(|g| g.kind == kind) else {
            return;
        };
        match (session.route, session.world) {
            (Route::Forward, _) => {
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
            (Route::Pan, World::Pan { samples, .. }) if !cancelled && !self.session_locked() => {
                let velocity = release_velocity(&samples, time_ms);
                if self.config.animation.enabled && velocity.magnitude2() > 0.0 {
                    self.wgpu_state.camera_controller.glide(velocity);
                }
            }
            (Route::FourFinger, _) => self.switch_gesture_ended(cancelled),
            _ => {}
        }
    }
}

delegate_pointer_gestures!(SpatilState);

#[cfg(test)]
#[path = "../tests/input/gestures.rs"]
mod tests;
