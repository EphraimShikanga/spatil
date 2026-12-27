//! How windows arrange themselves: curved walls and the tidy desk.

use cgmath::Vector3;

/// The tidy desk: a window untouched this long drifts this far back, on a spring this soft.
pub const TIDY_AFTER_S: f32 = 20.0;
pub const TIDY_DEPTH: f32 = 1.4;
pub const TIDY_STIFFNESS: f32 = 6.0;

/// Curved walls: a window's home and yaw (degrees) bent by `amount` (0 flat, 1 a full arc)
/// around the eye at `centre` (x, z). Each window keeps its distance ahead as its radius and its
/// offset across as its arc length, and turns to face the eye.
pub fn bend(home: Vector3<f32>, yaw: f32, centre: [f32; 2], amount: f32) -> (Vector3<f32>, f32) {
    let [cx, cz] = centre;
    let radius = (cz - home.z).max(0.3);
    let angle = (home.x - cx) / radius;
    let bent = Vector3::new(cx + radius * angle.sin(), home.y, cz - radius * angle.cos());
    let t = amount.clamp(0.0, 1.0);
    (home + (bent - home) * t, yaw + (-angle.to_degrees() - yaw) * t)
}

/// The tidy desk: whether a window untouched for `untouched_s` seconds drifts back now.
pub fn drifts(untouched_s: f32, presented: bool, minimized: bool) -> bool {
    untouched_s >= TIDY_AFTER_S && !presented && !minimized
}

#[cfg(test)]
#[path = "tests/arrange.rs"]
mod tests;
