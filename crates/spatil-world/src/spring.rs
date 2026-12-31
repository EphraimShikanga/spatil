//! The springs that move the camera and the windows.

use cgmath::Vector3;

/// Longest spring step; a long frame is split so a stiff tether cannot blow up.
const MAX_STEP_S: f32 = 1.0 / 120.0;

/// One step of a spring with its own `damping`, taken whole however long `dt` is.
pub fn spring_step(
    pos: f32,
    vel: f32,
    anchor: f32,
    stiffness: f32,
    damping: f32,
    dt: f32,
) -> (f32, f32) {
    let accel = stiffness * (anchor - pos) - damping * vel;
    let vel = vel + accel * dt;
    (pos + vel * dt, vel)
}

/// How fast something may still be going when it has arrived, in distances that can't be seen per second.
const SLOW: f32 = 10.0;

/// One step of the same spring, which ends: within `near` of its target and hardly moving, it is
/// there. True: it still moves.
#[must_use]
pub fn spring_to(pos: f32, vel: f32, target: f32, stiffness: f32, damping: f32, dt: f32, near: f32) -> (f32, f32, bool) {
    let (pos, vel) = spring_step(pos, vel, target, stiffness, damping, dt);
    let there = (pos - target).abs() < near && vel.abs() < near * SLOW;
    if there { (target, 0.0, false) } else { (pos, vel, true) }
}

/// A critically damped spring toward `target`, so the dialog settles without overshoot.
pub fn critical_spring_step(
    position: Vector3<f32>,
    velocity: Vector3<f32>,
    target: Vector3<f32>,
    stiffness: f32,
    dt: f32,
) -> (Vector3<f32>, Vector3<f32>) {
    let damping = 2.0 * stiffness.sqrt();
    let (mut position, mut velocity) = (position, velocity);
    let steps = (dt / MAX_STEP_S).ceil().max(1.0);
    let h = dt / steps;
    for _ in 0..steps as u32 {
        velocity += ((target - position) * stiffness - velocity * damping) * h;
        position += velocity * h;
    }
    (position, velocity)
}

pub fn critical_spring_step_scalar(value: f32, velocity: f32, target: f32, stiffness: f32, dt: f32) -> (f32, f32) {
    let (p, v) = critical_spring_step(Vector3::new(value, 0.0, 0.0), Vector3::new(velocity, 0.0, 0.0), Vector3::new(target, 0.0, 0.0), stiffness, dt);
    (p.x, v.x)
}

#[cfg(test)]
#[path = "tests/spring.rs"]
mod tests;
