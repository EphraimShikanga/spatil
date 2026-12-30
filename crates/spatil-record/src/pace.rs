//! When to ask for the next picture, so that they come as often as wanted.

/// Of a frame's time: a picture this much too early is still the one that was wanted.
const EARLY: f64 = 0.4;
/// A screen up to this much faster than wanted gives all its pictures.
const SAME: f64 = 1.1;
/// Of a frame's time that the plan may move at each picture: no screen's 60 is exactly 60.
const FOLLOWS: f64 = 0.002;

pub struct Pace {
    fps: f64,
    frame: f64,
    /// When the last picture should have come; at most one frame before it did.
    due: f64,
}

impl Pace {
    pub fn new(fps: u32) -> Self {
        Self { fps: f64::from(fps), frame: 1e9 / f64::from(fps), due: 0.0 }
    }

    /// Keeps to the plan, not to when pictures happen to come: a late one is followed sooner.
    pub fn came(&mut self, at: i64) {
        let (at, most) = (at as f64, self.frame * FOLLOWS);
        self.due += self.frame;
        self.due = (self.due + (at - self.due).clamp(-most, most)).max(at - self.frame);
    }

    /// `hz`: how many the screen can give, zero if nobody knows.
    pub fn ask_at(&self, hz: f64) -> i64 {
        if (1.0..self.fps * SAME).contains(&hz) { 0 } else { (self.due + self.frame * (1.0 - EARLY)) as i64 }
    }
}

#[cfg(test)]
#[path = "tests/pace.rs"]
mod tests;
