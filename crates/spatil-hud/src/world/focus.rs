//! What a window's depth does to how it is seen: depth of field and the X-ray peek.

/// Depth of field's blur, px per unit of distance from the focus, and its most.
pub const BLUR_PER_UNIT: f32 = 3.0;
pub const MAX_BLUR: f32 = 5.0;
/// How quickly the focus pulls to a new distance: its time constant, seconds.
pub const FOCUS_PULL_S: f32 = 0.1;
/// The X-ray peek clears every window nearer than the farthest by more than this, units.
pub const XRAY_MARGIN: f32 = 0.22;

/// The blur, px, of a window `gap` units in front of or behind the focus.
pub fn blur(gap: f32) -> f32 {
    (gap.abs() * BLUR_PER_UNIT).min(MAX_BLUR)
}

/// The focus distance after `dt` seconds of pulling from `current` toward `target`.
pub fn pull_focus(current: f32, target: f32, dt: f32) -> f32 {
    current + (target - current) * (1.0 - (-dt.max(0.0) / FOCUS_PULL_S).exp())
}

/// Whether a window `distance` units away turns see-through while the peek is held.
pub fn see_through(distance: f32, farthest: f32) -> bool {
    distance < farthest - XRAY_MARGIN
}

#[cfg(test)]
#[path = "../tests/world/focus.rs"]
mod tests;
