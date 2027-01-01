//! When Spatil warns that the battery is low.

use serde::Deserialize;

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default)]
pub struct BatteryWarnings {
    /// Percent left at which the first warning comes.
    pub warn_at: f32,
    /// Percent left at which the last one comes, below the first.
    pub last_warn_at: f32,
}

impl Default for BatteryWarnings {
    fn default() -> Self {
        Self { warn_at: 15.0, last_warn_at: 5.0 }
    }
}

impl BatteryWarnings {
    const FIRST: [f32; 2] = [5.0, 50.0];
    const LAST: [f32; 2] = [2.0, 20.0];

    /// Back to the usual what is out of its range, and the last one below the first; says what was wrong.
    pub(crate) fn check(&mut self) -> Vec<String> {
        let usual = Self::default();
        let mut wrong = Vec::new();
        for (name, value, [low, high], usual) in
            [("warn_at", &mut self.warn_at, Self::FIRST, usual.warn_at), ("last_warn_at", &mut self.last_warn_at, Self::LAST, usual.last_warn_at)]
        {
            if !(low..=high).contains(value) {
                wrong.push(format!("[battery] {name} = {value}: expected a number from {low} to {high}; using {usual}"));
                *value = usual;
            }
        }
        if self.last_warn_at >= self.warn_at {
            let below = usual.last_warn_at.min(self.warn_at - 1.0);
            wrong.push(format!("[battery] last_warn_at = {}: expected less than warn_at, which is {}; using {below}", self.last_warn_at, self.warn_at));
            self.last_warn_at = below;
        }
        wrong
    }
}

#[cfg(test)]
#[path = "tests/battery.rs"]
mod tests;
