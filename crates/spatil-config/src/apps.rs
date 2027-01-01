//! What Spatil does for apps: asking for passwords, and noticing one that is frozen.

use std::time::Duration;

use serde::Deserialize;

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default)]
pub struct Passwords {
    /// Spatil is the one that asks when an app needs admin rights.
    pub enabled: bool,
}

impl Default for Passwords {
    fn default() -> Self {
        Self { enabled: true }
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default)]
pub struct Apps {
    /// Seconds an app may say nothing before you are told; 0: never.
    pub silent_s: f32,
}

impl Default for Apps {
    fn default() -> Self {
        Self { silent_s: 5.0 }
    }
}

impl Apps {
    const RANGE: [f32; 2] = [3.0, 60.0];

    /// None: you are never told.
    pub fn silent(&self) -> Option<Duration> {
        (self.silent_s > 0.0).then(|| Duration::from_secs_f32(self.silent_s))
    }

    /// Back to the usual when it is neither 0 nor in its range; says what was wrong.
    pub(crate) fn check(&mut self) -> Option<String> {
        let [low, high] = Self::RANGE;
        if self.silent_s == 0.0 || (low..=high).contains(&self.silent_s) {
            return None;
        }
        let usual = Self::default().silent_s;
        let bad = std::mem::replace(&mut self.silent_s, usual);
        Some(format!("[apps] silent_s = {bad}: expected 0 (never) or a number from {low} to {high}; using {usual}"))
    }
}

#[cfg(test)]
#[path = "tests/apps.rs"]
mod tests;
