//! CSS timing functions and transitions, for the motions the design specifies exactly.

pub use spatil_world::spring::{spring_step, spring_to};

pub type Curve = [f32; 4];

pub const EASE: Curve = [0.25, 0.1, 0.25, 1.0];
pub const EASE_IN_OUT: Curve = [0.42, 0.0, 0.58, 1.0];
pub const EASE_OUT: Curve = [0.0, 0.0, 0.58, 1.0];

/// `cubic-bezier(x1, y1, x2, y2)` evaluated at time `t`.
pub fn cubic_bezier(curve: Curve, t: f32) -> f32 {
    let [x1, y1, x2, y2] = curve;
    let t = t.clamp(0.0, 1.0);
    let bez = |a: f32, b: f32, s: f32| {
        let u = 1.0 - s;
        3.0 * u * u * s * a + 3.0 * u * s * s * b + s * s * s
    };
    let (mut lo, mut hi) = (0.0_f32, 1.0_f32);
    for _ in 0..28 {
        let mid = (lo + hi) * 0.5;
        if bez(x1, x2, mid) < t {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    bez(y1, y2, (lo + hi) * 0.5)
}

/// A CSS `transition` on one value: retargeting starts from wherever it is now.
#[derive(Debug, Clone, Copy, Default)]
pub struct Tween {
    from: f32,
    to: f32,
    elapsed_ms: f32,
    duration_ms: f32,
    curve: Curve,
}

impl Tween {
    pub fn new(value: f32, duration_ms: f32, curve: Curve) -> Self {
        Self { from: value, to: value, elapsed_ms: duration_ms, duration_ms, curve }
    }

    pub fn set(&mut self, target: f32) {
        if (target - self.to).abs() > f32::EPSILON {
            self.from = self.value();
            self.to = target;
            self.elapsed_ms = 0.0;
        }
    }

    /// True: it still moves.
    #[must_use]
    pub fn tick(&mut self, dt_ms: f32) -> bool {
        self.elapsed_ms = (self.elapsed_ms + dt_ms).min(self.duration_ms);
        self.elapsed_ms < self.duration_ms
    }

    pub fn progress(&self) -> f32 {
        if self.duration_ms <= 0.0 { 1.0 } else { self.elapsed_ms / self.duration_ms }
    }

    pub fn value(&self) -> f32 {
        // The curve is solved numerically, so a finished tween returns its target exactly.
        let t = self.progress();
        if t >= 1.0 { self.to } else { self.from + (self.to - self.from) * cubic_bezier(self.curve, t) }
    }
}

/// Of something that goes from 0 to 1: a fifth of a pixel on the widest card, a tenth of a step of colour.
pub const UNSEEN: f32 = 1.0 / 2048.0;

#[derive(Default, Clone, Copy)]
pub struct Eased {
    pub value: f32,
    velocity: f32,
}

impl Eased {
    pub fn snap(&mut self, value: f32) {
        self.value = value;
        self.velocity = 0.0;
    }

    /// True: it still moves.
    #[must_use]
    pub fn tick(&mut self, target: f32, stiffness: f32, damping: f32, dt: f32) -> bool {
        let (value, velocity, moves) = spring_to(self.value, self.velocity, target, stiffness, damping, dt, UNSEEN);
        self.value = value.clamp(-0.2, 1.2);
        self.velocity = velocity;
        moves
    }
}

#[cfg(test)]
#[path = "tests/motion.rs"]
mod tests;
