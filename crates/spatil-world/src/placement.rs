//! Where new windows stand, and which window lies in a direction.

use cgmath::Vector3;
use spatil_config::Direction;

pub fn strata_window_placement(window_id: u32) -> Vector3<f32> {
    const COLS: u32 = 3;
    const SPACING_X: f32 = 0.9;
    const ROW_UP: f32 = 0.5;
    const ROW_BACK: f32 = 0.6;
    let index = window_id.saturating_sub(1);
    let col = (index % COLS) as f32;
    let row = (index / COLS) as f32;
    let x = (col - (COLS as f32 - 1.0) / 2.0) * SPACING_X;
    Vector3::new(x, row * ROW_UP, -row * ROW_BACK)
}

pub fn aether_window_placement(window_id: u32, z_layer_gap: f32) -> Vector3<f32> {
    const COLS: u32 = 3;
    const SPACING: f32 = 0.9;
    let index = window_id.saturating_sub(1);
    let col = (index % COLS) as f32;
    let row = (index / COLS) as f32;
    let x = (col - (COLS as f32 - 1.0) / 2.0) * SPACING;
    let y = -row * SPACING;
    let z = -(index as f32) * z_layer_gap;
    Vector3::new(x, y, z)
}

/// The candidate nearest `origin` in `direction` on the view plane, or the furthest the other
/// way when nothing lies there.
pub fn pick_in_direction<T: Copy>(
    origin: (f32, f32),
    candidates: &[(T, (f32, f32))],
    direction: Direction,
) -> Option<T> {
    /// How many times more a unit sideways costs than a unit ahead.
    const OFF_AXIS_PENALTY: f32 = 2.0;
    /// Roughly a 70-degree cone: anything wider is not in that direction at all.
    const MIN_ALIGNMENT: f32 = 0.3;

    let (ox, oy) = origin;
    let (dx, dy) = direction.screen_step();

    let mut forward: Option<(f32, T)> = None;
    let mut wrapped: Option<(f32, T)> = None;
    for &(window, (x, y)) in candidates {
        let (rx, ry) = (x - ox, y - oy);
        let distance = (rx * rx + ry * ry).sqrt();
        if distance < 1e-4 {
            continue;
        }
        // The axis is a unit vector, so the dot is the signed distance along it and
        // the cross magnitude the distance across
        let along = rx * dx + ry * dy;
        let across = (rx * dy - ry * dx).abs();
        let alignment = along / distance;
        if alignment > MIN_ALIGNMENT {
            let score = along + across * OFF_AXIS_PENALTY;
            if forward.is_none_or(|(best, _)| score < best) {
                forward = Some((score, window));
            }
        } else if alignment < -MIN_ALIGNMENT && wrapped.is_none_or(|(best, _)| -along > best) {
            wrapped = Some((-along, window));
        }
    }

    forward.or(wrapped).map(|(_, window)| window)
}

#[cfg(test)]
#[path = "tests/placement.rs"]
mod tests;
