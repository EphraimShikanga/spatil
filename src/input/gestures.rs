//! Touchpad gestures: routed once at begin to the world or the client under the pointer.

use cgmath::{EuclideanSpace, InnerSpace, Vector3, Zero};
use smithay::delegate_pointer_gestures;
use smithay::input::pointer::{
    GestureHoldBeginEvent, GestureHoldEndEvent, GesturePinchBeginEvent, GesturePinchEndEvent,
    GesturePinchUpdateEvent, GestureSwipeBeginEvent, GestureSwipeEndEvent, GestureSwipeUpdateEvent,
};
use smithay::utils::{Logical, Point, SERIAL_COUNTER};

use crate::input::raycast::{self, raycast_entity};
use crate::scene::components::Velocity;
use crate::scene::mode::SceneMode;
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
    pub fn load_gesture_config(&self, gestures: &crate::config::Gestures, initial: bool) {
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
mod tests {
    use super::*;
    use crate::scene::camera_controller::CameraController;
    use GestureKind::*;

    fn free(fingers: u32) -> RouteInput {
        RouteInput { fingers, enabled: true, ..Default::default() }
    }

    #[test]
    fn the_world_gestures_on_open_ground() {
        assert_eq!(route(Swipe, &free(3)), Route::Pan);
        assert_eq!(route(Swipe, &free(4)), Route::FourFinger);
        assert_eq!(route(Pinch, &free(2)), Route::Pinch);
        assert_eq!(route(Hold, &free(3)), Route::Forward, "nothing moving: a hold is the client's");
        assert_eq!(route(Hold, &RouteInput { momentum: true, ..free(2) }), Route::StopMomentum);
    }

    #[test]
    fn other_finger_counts_are_the_clients() {
        assert_eq!(route(Swipe, &free(2)), Route::Forward);
        assert_eq!(route(Swipe, &free(5)), Route::Forward);
        assert_eq!(route(Pinch, &free(3)), Route::Forward);
    }

    #[test]
    fn the_lock_wins_then_the_hud() {
        let locked = RouteInput { locked: true, over_hud: true, momentum: true, ..free(3) };
        for kind in [Swipe, Pinch, Hold] {
            assert_eq!(route(kind, &locked), Route::Forward, "to the lock surface, or nowhere");
        }
        let hud = RouteInput { over_hud: true, constrained: true, ..free(3) };
        assert_eq!(route(Swipe, &hud), Route::Drop);
        assert_eq!(route(Pinch, &RouteInput { over_hud: true, ..free(2) }), Route::Drop);
    }

    #[test]
    fn disabled_or_constrained_forwards_everything() {
        for i in [RouteInput { enabled: false, ..free(3) }, RouteInput { constrained: true, ..free(3) }] {
            assert_eq!(route(Swipe, &i), Route::Forward);
            assert_eq!(route(Swipe, &RouteInput { fingers: 4, ..i }), Route::Forward);
            assert_eq!(route(Pinch, &RouteInput { fingers: 2, ..i }), Route::Forward);
            assert_eq!(route(Hold, &RouteInput { momentum: true, ..i }), Route::Forward);
        }
    }

    #[test]
    fn a_raised_window_keeps_the_world_still_but_not_the_switcher() {
        let modal = RouteInput { modal: true, momentum: true, ..free(3) };
        assert_eq!(route(Swipe, &modal), Route::Forward);
        assert_eq!(route(Pinch, &RouteInput { fingers: 2, world_modifier: true, ..modal }), Route::Forward);
        assert_eq!(route(Hold, &modal), Route::Forward);
        assert_eq!(route(Swipe, &RouteInput { fingers: 4, ..modal }), Route::FourFinger);
    }

    #[test]
    fn a_pinch_over_a_window_is_the_apps_unless_the_world_modifier_is_held() {
        let over = RouteInput { over_window: true, ..free(2) };
        assert_eq!(route(Pinch, &over), Route::Forward);
        assert_eq!(route(Pinch, &RouteInput { world_modifier: true, ..over }), Route::Pinch);
        assert_eq!(route(Swipe, &RouteInput { fingers: 3, ..over }), Route::Pan, "three fingers always pan");
    }

    #[test]
    fn the_axis_is_picked_past_the_threshold_by_the_larger_component() {
        assert_eq!(axis_lock((30.0, 20.0)), None);
        assert_eq!(axis_lock((35.0, 25.0)), Some(SwipeAxis::Horizontal));
        assert_eq!(axis_lock((-10.0, 45.0)), Some(SwipeAxis::Vertical));
    }

    #[test]
    fn swiping_left_steps_forward_every_160_after_40() {
        assert_eq!(switch_target(0.0), 0);
        assert_eq!(switch_target(-40.0), 0);
        assert_eq!(switch_target(-41.0), 1);
        assert_eq!(switch_target(-199.0), 1);
        assert_eq!(switch_target(-201.0), 2);
        assert_eq!(switch_target(-361.0), 3);
        assert_eq!(switch_target(41.0), -1, "right steps back");
        assert_eq!(switch_target(250.0), -2);
    }

    #[test]
    fn the_release_speed_is_the_last_50ms() {
        let x = |v: f32| Vector3::new(v, 0.0, 0.0);
        // Slow at first, then 0.1 per 10 ms for the last 40 ms: 10 units/s.
        let samples = [(0, 100, x(5.0)), (100, 110, x(0.1)), (110, 120, x(0.1)), (120, 130, x(0.1)), (130, 140, x(0.1))];
        let v = release_velocity(&samples, 145);
        assert!((v.x - 10.0).abs() < 1e-3, "{v:?}");
        assert_eq!(release_velocity(&samples, 300), Vector3::zero(), "fingers that stopped don't throw");
        assert_eq!(release_velocity(&[], 10), Vector3::zero());
    }

    #[test]
    fn a_pinch_to_twice_the_size_halves_the_distance_to_the_pivot() {
        let pivot = Vector3::new(1.0, 0.5, 0.0);
        let mut c = CameraController::default();
        let eye = |c: &CameraController| c.pan + Vector3::new(0.0, 0.0, 3.0) * c.zoom;
        let before = (eye(&c) - pivot).magnitude();
        // Scale grows 1.0 -> 1.5 -> 2.0 over two updates.
        for (last, now) in [(1.0, 1.5), (1.5, 2.0)] {
            c.zoom_toward(pivot, pinch_steps(last, now, 1.0, 0.1), 0.1);
        }
        let after = (eye(&c) - pivot).magnitude();
        assert!((after / before - 0.5).abs() < 1e-4, "{after} vs {before}");
        // pinch_speed scales the exponent.
        let doubled = pinch_steps(1.0, 2.0, 2.0, 0.1);
        assert!((doubled - 2.0 * pinch_steps(1.0, 2.0, 1.0, 0.1)).abs() < 1e-4);
        assert!(pinch_steps(1.0, 0.5, 1.0, 0.1) < 0.0, "pinching in zooms out");
    }

    #[test]
    fn a_pixel_spans_more_world_further_away() {
        let near = units_per_pixel(1.0, 45.0, 1000.0);
        assert!((units_per_pixel(2.0, 45.0, 1000.0) - 2.0 * near).abs() < 1e-7);
        // The whole screen height at depth d is 2 d tan(fovy/2).
        assert!((near * 1000.0 - 2.0 * (22.5f32).to_radians().tan()).abs() < 1e-5);
    }

    #[test]
    fn the_world_follows_the_fingers() {
        let (right, up) = (Vector3::unit_x(), Vector3::unit_y());
        // Fingers right and down: the camera goes left and up, so the world moves right and down.
        let d = pan_delta((10.0, 5.0), right, up, 0.01, 1.0);
        assert!((d - Vector3::new(-0.1, 0.05, 0.0)).magnitude() < 1e-6, "{d:?}");
        assert!((pan_delta((10.0, 0.0), right, up, 0.01, 2.0).x + 0.2).abs() < 1e-6);
    }
}
