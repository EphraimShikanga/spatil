//! How far back the whole of something is in view.

pub fn fit_distance(fovy_degrees: f32, height: f32, fill: f32) -> f32 {
    let half_fov = (fovy_degrees * 0.5).to_radians();
    height / (2.0 * fill.clamp(0.05, 1.0) * half_fov.tan())
}

#[cfg(test)]
#[path = "tests/mode.rs"]
mod tests;
