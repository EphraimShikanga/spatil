//! The view the user asked for, sprung toward each frame.

use cgmath::{Deg, InnerSpace, Quaternion, Rotation, Rotation3, Vector3, Zero};

use crate::animation::Physics;
use crate::spring::spring_step;

const ZOOM_MIN: f32 = 0.25;
const ZOOM_MAX: f32 = 4.0;
/// Short of 90, where the orbit basis degenerates against the world up-axis.
const PITCH_LIMIT: f32 = 85.0;
const WALK_FRACTION: f32 = 0.25;
const WALK_MIN: f32 = 0.1;
/// World units per second under which a glide stops.
const GLIDE_REST: f32 = 0.01;

/// One step of a released pan: the distance moved and the speed left, decaying like a throw.
pub fn glide_step(velocity: Vector3<f32>, dt: f32, damping: f32) -> (Vector3<f32>, Vector3<f32>) {
    let moved = velocity * dt;
    let left = velocity * damping.clamp(1e-6, 1.0).powf(dt);
    if left.magnitude() < GLIDE_REST { (moved, Vector3::zero()) } else { (moved, left) }
}

#[derive(Debug, Clone, Copy)]
pub struct CameraController {
    pub orbit_yaw: f32,
    pub orbit_pitch: f32,
    pub pan: Vector3<f32>,
    pub zoom: f32,
    /// The lowest pitch allowed now: in Strata, the one that keeps the eye above the floor.
    pitch_floor: f32,
    /// The pan request's own velocity after a released gesture pan.
    glide: Vector3<f32>,
    current: View,
    velocity: View,
}

/// Where the camera is headed, as the user set it: what a pose is restored to.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CameraPose {
    pub yaw: f32,
    pub pitch: f32,
    pub pan: Vector3<f32>,
    pub zoom: f32,
}

#[derive(Debug, Clone, Copy)]
struct View {
    yaw: f32,
    pitch: f32,
    pan: Vector3<f32>,
    zoom: f32,
}

impl Default for CameraController {
    fn default() -> Self {
        let rest = View { yaw: 0.0, pitch: 0.0, pan: Vector3::zero(), zoom: 1.0 };
        Self {
            orbit_yaw: 0.0,
            orbit_pitch: 0.0,
            pan: Vector3::zero(),
            zoom: 1.0,
            pitch_floor: -PITCH_LIMIT,
            glide: Vector3::zero(),
            current: rest,
            velocity: View { zoom: 0.0, ..rest },
        }
    }
}

impl CameraController {
    pub fn orbit(&mut self, yaw_delta: f32, pitch_delta: f32) {
        self.orbit_yaw += yaw_delta;
        self.orbit_pitch = (self.orbit_pitch + pitch_delta).clamp(self.pitch_floor, PITCH_LIMIT);
    }

    /// An orbit that turns the eye around `pivot` instead of the look-at: the pan turns with
    /// it. `base_orbit` is the framing's own orbit (degrees), which the yaw adds to.
    pub fn orbit_about(&mut self, pivot: Vector3<f32>, yaw_delta: f32, pitch_delta: f32, base_orbit: f32) {
        let (yaw, pitch) = (self.orbit_yaw, self.orbit_pitch);
        self.orbit(yaw_delta, pitch_delta);
        let (turned, tilted) = (self.orbit_yaw - yaw, self.orbit_pitch - pitch);
        let o = (base_orbit + self.orbit_yaw).to_radians();
        // Raising the elevation turns the eye about the view's right axis the negative way.
        let right = Vector3::new(o.cos(), 0.0, -o.sin());
        let r = Quaternion::from_axis_angle(right, Deg(-tilted)) * Quaternion::from_angle_y(Deg(turned));
        self.glide = Vector3::zero();
        self.pan = pivot + r.rotate_vector(self.pan - pivot);
    }

    /// No pitch below `floor` (degrees), so a drag past it doesn't wind up out of sight.
    pub fn hold_pitch_above(&mut self, floor: f32) {
        self.pitch_floor = floor.clamp(-PITCH_LIMIT, PITCH_LIMIT);
        self.orbit_pitch = self.orbit_pitch.max(self.pitch_floor);
    }

    pub fn pan_by(&mut self, delta: Vector3<f32>) {
        self.pan += delta;
    }

    pub fn look_at(&mut self, point: Vector3<f32>) {
        self.glide = Vector3::zero();
        self.pan = point;
    }

    pub fn glide(&mut self, velocity: Vector3<f32>) {
        self.glide = velocity;
    }

    pub fn stop_glide(&mut self) {
        self.glide = Vector3::zero();
    }

    pub fn gliding(&self) -> bool {
        self.glide != Vector3::zero()
    }

    pub fn zoom_toward(&mut self, pivot: Vector3<f32>, steps: f32, speed: f32) {
        let next = self.zoom * (1.0 - speed).powf(steps);
        if (ZOOM_MIN..=ZOOM_MAX).contains(&next) {
            let factor = next / self.zoom;
            self.zoom = next;
            self.pan = self.pan * factor + pivot * (1.0 - factor);
        } else {
            self.zoom = next.clamp(ZOOM_MIN, ZOOM_MAX);
            // Inward only: dollying out past the far clamp would fling into the void.
            if steps > 0.0 {
                self.dolly_toward(pivot, steps);
            }
        }
    }

    fn dolly_toward(&mut self, pivot: Vector3<f32>, steps: f32) {
        let to = pivot - self.pan;
        let len = to.magnitude();
        if len < 1e-4 {
            return;
        }
        let mag = ((len * WALK_FRACTION).max(WALK_MIN) * steps).min(len);
        self.pan += to / len * mag;
    }

    pub fn pose(&self) -> CameraPose {
        CameraPose { yaw: self.orbit_yaw, pitch: self.orbit_pitch, pan: self.pan, zoom: self.zoom }
    }

    pub fn set_pose(&mut self, pose: CameraPose) {
        self.glide = Vector3::zero();
        self.orbit_yaw = pose.yaw;
        self.orbit_pitch = pose.pitch;
        self.pan = pose.pan;
        self.zoom = pose.zoom;
    }

    pub fn reset(&mut self) {
        self.glide = Vector3::zero();
        self.orbit_yaw = 0.0;
        self.orbit_pitch = 0.0;
        self.pan = Vector3::zero();
        self.zoom = 1.0;
    }

    pub fn tick(&mut self, dt_ms: f32, physics: Physics) {
        let dt = (dt_ms / 1000.0).min(0.05);
        if dt <= 0.0 {
            return;
        }
        if self.gliding() {
            let (moved, left) = glide_step(self.glide, dt, physics.damping);
            self.pan += moved;
            self.glide = left;
        }
        let (k, d) = (physics.spring_stiffness, physics.spring_damping);
        let step = |pos: &mut f32, vel: &mut f32, anchor: f32| {
            let (p, v) = spring_step(*pos, *vel, anchor, k, d, dt);
            *pos = p;
            *vel = v;
        };
        step(&mut self.current.yaw, &mut self.velocity.yaw, self.orbit_yaw);
        step(&mut self.current.pitch, &mut self.velocity.pitch, self.orbit_pitch);
        step(&mut self.current.zoom, &mut self.velocity.zoom, self.zoom);
        for axis in 0..3 {
            step(&mut self.current.pan[axis], &mut self.velocity.pan[axis], self.pan[axis]);
        }
    }

    pub fn smoothed(&self) -> (f32, f32, Vector3<f32>, f32) {
        (
            self.current.yaw,
            self.current.pitch,
            self.current.pan,
            self.current.zoom.clamp(ZOOM_MIN, ZOOM_MAX),
        )
    }
}

#[cfg(test)]
#[path = "tests/camera_controller.rs"]
mod tests;
