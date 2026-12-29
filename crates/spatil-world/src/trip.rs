//! The flight, or the fade, from one place to another.

use std::f32::consts::{PI, TAU};

use cgmath::{InnerSpace, Rotation, Vector3, Zero};

use crate::body::{PITCH_LIMIT, Pose};
use crate::landing::Window;

/// How long a flight takes, unless it is told otherwise.
pub const FLIGHT_S: f32 = 0.42;
pub const FADE_S: f32 = 0.26;
/// Room left beside a window when passing its edge.
const EDGE_ROOM: f32 = 0.15;
/// The widest turn worth taking to keep facing a window on the way around it.
const WIDEST_TURN: f32 = 220.0 * PI / 180.0;
/// Most of a new flight's length that the old one's speed may bend it by.
const CARRY: f32 = 1.5;

/// How fast the pose is changing: position, heading and pitch per second.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Speed {
    pub position: Vector3<f32>,
    pub heading: f32,
    pub pitch: f32,
}

impl Speed {
    pub const ZERO: Self = Self { position: Vector3::new(0.0, 0.0, 0.0), heading: 0.0, pitch: 0.0 };

    pub fn between(from: &Pose, to: &Pose, dt: f32) -> Self {
        if dt <= 0.0 {
            return Self::ZERO;
        }
        Self {
            position: (to.position - from.position) / dt,
            heading: wrap(to.heading - from.heading) / dt,
            pitch: (to.pitch - from.pitch) / dt,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Trip {
    from: Pose,
    to: Pose,
    /// Signed, and not always the short way round.
    turn: f32,
    beside: Option<Vector3<f32>>,
    /// Which way is out of the window's front, when passing beside it.
    out: Vector3<f32>,
    carried: Speed,
    fades: bool,
    elapsed: f32,
    length: f32,
}

impl Trip {
    /// `around` is the window being landed on, which the flight must not pass through.
    pub fn fly(from: Pose, to: Pose, speed: Speed, around: Option<&Window>, length: f32) -> Self {
        let mut turn = wrap(to.heading - from.heading);
        let passing = around.and_then(|w| Some((w, side_to_pass(w, from.position, to.position)?)));
        let mut carried = Speed::ZERO;
        let (mut beside, mut out) = (None, Vector3::zero());
        if let Some((window, side)) = passing {
            let edge = window.size[0] / 2.0 + EDGE_ROOM;
            let up = window.rotation.rotate_vector(Vector3::unit_y());
            let height = ((from.position + to.position) / 2.0 - window.centre).dot(up);
            beside = Some(window.centre + window.right() * side * edge + up * height);
            out = window.normal();
            let other_way = turn - TAU * turn.signum();
            if turn * side > 0.0 && other_way.abs() <= WIDEST_TURN {
                turn = other_way;
            }
        } else {
            let reach = |v: f32, span: f32| v.clamp(-CARRY * span.abs(), CARRY * span.abs()) / length;
            let far = (to.position - from.position).magnitude();
            let moved = speed.position * length;
            let too_fast = (moved.magnitude() / (CARRY * far).max(1e-6)).max(1.0);
            carried = Speed {
                position: speed.position / too_fast,
                heading: reach(speed.heading * length, turn),
                pitch: reach(speed.pitch * length, to.pitch - from.pitch),
            };
        }
        Self { from, to, turn, beside, out, carried, fades: false, elapsed: 0.0, length }
    }

    /// `veil` is how dark the view already is.
    pub fn fade(from: Pose, to: Pose, veil: f32) -> Self {
        Self {
            from,
            to,
            turn: 0.0,
            beside: None,
            out: Vector3::zero(),
            carried: Speed::ZERO,
            fades: true,
            elapsed: veil.clamp(0.0, 1.0) * FADE_S / 2.0,
            length: FADE_S,
        }
    }

    pub fn to(&self) -> &Pose {
        &self.to
    }

    pub fn advance(&mut self, dt: f32) {
        self.elapsed += dt.max(0.0);
    }

    pub fn done(&self) -> bool {
        self.elapsed >= self.length
    }

    /// How much of the view the fade covers, 0 to 1.
    pub fn veil(&self) -> f32 {
        if !self.fades {
            return 0.0;
        }
        1.0 - (1.0 - 2.0 * (self.elapsed / self.length).clamp(0.0, 1.0)).abs()
    }

    pub fn pose(&self) -> Pose {
        let t = (self.elapsed / self.length).clamp(0.0, 1.0);
        if self.fades {
            return if t < 0.5 { self.from } else { self.to };
        }
        if t >= 1.0 {
            return self.to;
        }
        let s = t * t * (3.0 - 2.0 * t);
        let coast = self.length * t * (1.0 - t) * (1.0 - t);
        let pitch = self.from.pitch + (self.to.pitch - self.from.pitch) * s + self.carried.pitch * coast;
        Pose {
            position: self.place(s) + self.carried.position * coast,
            heading: self.from.heading + self.turn * s + self.carried.heading * coast,
            pitch: pitch.clamp(-PITCH_LIMIT, PITCH_LIMIT),
        }
    }

    fn place(&self, s: f32) -> Vector3<f32> {
        let (a, b) = (self.from.position, self.to.position);
        let Some(mid) = self.beside else {
            return a + (b - a) * s;
        };
        // Two cubics meeting at `mid`, both heading straight out of the window's front there.
        // Neither one's ends move along `out`, so neither can cross the window's plane early.
        let flat = |v: Vector3<f32>| v - self.out * v.dot(self.out);
        let (first, second) = ((mid - a).magnitude(), (b - mid).magnitude());
        let split = (first / (first + second).max(1e-6)).clamp(0.05, 0.95);
        let through = self.out * (b - a).dot(self.out);
        if s < split {
            cubic(a, flat(mid - a), mid, through * split, s / split)
        } else {
            cubic(mid, through * (1.0 - split), b, flat(b - mid), (s - split) / (1.0 - split))
        }
    }
}

/// Which side (1 right, -1 left) to pass `window` on, if the straight way goes through it.
fn side_to_pass(window: &Window, from: Vector3<f32>, to: Vector3<f32>) -> Option<f32> {
    let (a, b) = (from - window.centre, to - window.centre);
    let (za, zb) = (a.dot(window.normal()), b.dot(window.normal()));
    if za >= 0.0 || zb <= 0.0 {
        return None;
    }
    let through = a + (b - a) * (za / (za - zb));
    let x = through.dot(window.right());
    let y = through.dot(window.rotation.rotate_vector(Vector3::unit_y()));
    let clear = x.abs() > window.size[0] / 2.0 + EDGE_ROOM || y.abs() > window.size[1] / 2.0 + EDGE_ROOM;
    (!clear).then_some(if x < 0.0 { -1.0 } else { 1.0 })
}

fn cubic(a: Vector3<f32>, leaving: Vector3<f32>, b: Vector3<f32>, arriving: Vector3<f32>, t: f32) -> Vector3<f32> {
    let (t2, t3) = (t * t, t * t * t);
    a * (2.0 * t3 - 3.0 * t2 + 1.0) + leaving * (t3 - 2.0 * t2 + t) + b * (3.0 * t2 - 2.0 * t3) + arriving * (t3 - t2)
}

/// The same angle within half a turn of zero.
pub fn wrap(angle: f32) -> f32 {
    let a = angle.rem_euclid(TAU);
    if a > PI { a - TAU } else { a }
}

#[cfg(test)]
#[path = "tests/trip.rs"]
mod tests;
