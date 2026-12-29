//! A tap on a modifier: down and up again, alone and soon.

use std::time::{Duration, Instant};

/// Held longer, it was for something else, or you changed your mind.
const SOON: Duration = Duration::from_millis(400);
/// How far the mouse may drift meanwhile, in pixels.
const SLACK: f64 = 4.0;

#[derive(Debug, Default)]
pub struct Tap {
    /// The only key pressed since nothing was held: its code, its symbol and when.
    down: Option<(u32, u32, Instant)>,
    drift: (f64, f64),
}

impl Tap {
    /// A key went down. `alone`: no modifier was held.
    pub fn pressed(&mut self, code: u32, sym: u32, alone: bool, now: Instant) {
        self.down = alone.then_some((code, sym, now));
        self.drift = (0.0, 0.0);
    }

    /// A key came up. Its symbol, if that was a tap.
    pub fn released(&mut self, code: u32, now: Instant) -> Option<u32> {
        let (down, sym, since) = self.down.take()?;
        (down == code && now - since <= SOON).then_some(sym)
    }

    pub fn moved(&mut self, x: f64, y: f64) {
        self.drift = (self.drift.0 + x, self.drift.1 + y);
        if self.drift.0.hypot(self.drift.1) > SLACK {
            self.spoil();
        }
    }

    /// Something else was done meanwhile.
    pub fn spoil(&mut self) {
        self.down = None;
    }
}

#[cfg(test)]
#[path = "../tests/input/tap.rs"]
mod tests;
