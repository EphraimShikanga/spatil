//! Every time and curve that two movements or more share, by what it is for. Times are in milliseconds.

/// A card, a plate or a window that comes or goes without moving.
pub const FADE: f32 = 160.0;
/// What is shown as another thing takes its place, until it is gone.
pub const GIVES_WAY: f32 = 100.0;
/// What could be pressed, or landed on, lights up.
pub const LIGHTS_UP: f32 = 120.0;
/// What slides out from under the orb.
pub const SLIDE: f32 = 380.0;
/// The same thing's fade on its way.
pub const SLIDE_FADE: f32 = 180.0;
/// How fast a card's lower edge, and a list in it, follow where they should be. Per second, not milliseconds.
pub const GLIDES: f32 = 16.0;

/// How a movement is spread over its time.
pub mod curve {
    pub type Curve = [f32; 4];

    /// A fade with no reason to be another.
    pub const EASE: Curve = [0.25, 0.1, 0.25, 1.0];
    /// What goes somewhere and may come back.
    pub const EASE_IN_OUT: Curve = [0.42, 0.0, 0.58, 1.0];
    pub const EASE_OUT: Curve = [0.0, 0.0, 0.58, 1.0];
    /// What slides or grows out of the orb: off at once, and it settles slowly.
    pub const SETTLES: Curve = [0.2, 0.9, 0.25, 1.0];

    /// Slow at both ends, for a movement that has no time of its own.
    pub fn smooth(t: f32) -> f32 {
        let t = t.clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    }
}
