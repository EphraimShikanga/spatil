//! What the drawer's search box finds, and the timer you can start from it.

use serde::Deserialize;

use crate::SpatilConfig;

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default)]
pub struct Search {
    /// Any of `FINDS`.
    pub finds: Vec<String>,
    /// How long picking an app counts towards its place, in days; 0 keeps nothing.
    pub remember_days: f32,
    pub forgive_typos: bool,
}

pub const FINDS: [&str; 4] = ["windows", "apps", "workspaces", "panels"];

impl Default for Search {
    fn default() -> Self {
        Self { finds: FINDS.map(String::from).to_vec(), remember_days: 90.0, forgive_typos: true }
    }
}

impl Search {
    pub fn finds(&self, what: &str) -> bool {
        self.finds.iter().any(|name| name == what)
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default)]
pub struct Timer {
    /// The line round the screen that gets shorter.
    pub line: bool,
    pub line_width: f32,
    /// A finished timer shows over a fullscreen window and with Focus on.
    pub interrupts: bool,
}

impl Default for Timer {
    fn default() -> Self {
        Self { line: true, line_width: 3.0, interrupts: true }
    }
}

/// Drops what it can't find; one message for each.
pub(crate) fn check(config: &mut SpatilConfig) -> Vec<String> {
    let mut errors = Vec::new();
    config.search.finds.retain_mut(|name| {
        *name = name.trim().to_ascii_lowercase();
        let known = FINDS.contains(&name.as_str());
        if !known {
            errors.push(format!("[search] finds: \"{name}\" isn't one of {}; leaving it out", FINDS.join(", ")));
        }
        known
    });
    errors
}

#[cfg(test)]
#[path = "tests/search.rs"]
mod tests;
