//! What a window's depth does to how it is seen: the X-ray peek.

/// The X-ray peek clears every window nearer than the farthest by more than this, units.
pub const XRAY_MARGIN: f32 = 0.22;

/// Whether a window `distance` units away turns see-through while the peek is held.
pub fn see_through(distance: f32, farthest: f32) -> bool {
    distance < farthest - XRAY_MARGIN
}

#[cfg(test)]
#[path = "tests/focus.rs"]
mod tests;
