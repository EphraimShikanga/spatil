//! Which apps are picked in the drawer, and how that fades.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// How often a pick halves while it is remembered.
const HALVES: f32 = 3.0;

#[derive(Debug, Clone, Default, PartialEq, Deserialize, Serialize)]
#[serde(transparent)]
pub struct Habits(BTreeMap<String, Habit>);

#[derive(Debug, Clone, Copy, Default, PartialEq, Deserialize, Serialize)]
#[serde(default)]
struct Habit {
    /// The picks, each worth less the older it was on `day`.
    score: f32,
    /// The day of the last one, since 1970.
    day: u32,
}

impl Habit {
    fn on(self, today: u32, days: f32) -> f32 {
        self.score * 0.5_f32.powf(today.saturating_sub(self.day) as f32 * HALVES / days)
    }
}

impl Habits {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Forgets the apps not picked for `days`; with 0 all of them. True if there were any.
    pub fn forget(&mut self, today: u32, days: f32) -> bool {
        let before = self.0.len();
        self.0.retain(|_, habit| habit.score.is_finite() && (today.saturating_sub(habit.day) as f32) < days);
        self.0.len() != before
    }

    pub fn pick(&mut self, app: &str, today: u32, days: f32) {
        self.forget(today, days);
        if days > 0.0 {
            let score = self.0.get(app).map_or(0.0, |habit| habit.on(today, days)) + 1.0;
            self.0.insert(app.to_string(), Habit { score: (score * 1000.0).round() / 1000.0, day: today });
        }
    }

    /// What each app is worth today.
    pub fn weights(&self, today: u32, days: f32) -> Vec<(String, f32)> {
        self.0.iter().map(|(app, habit)| (app.clone(), if days > 0.0 { habit.on(today, days) } else { 0.0 })).collect()
    }
}

#[cfg(test)]
#[path = "tests/habits.rs"]
mod tests;
