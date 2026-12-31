//! X11 apps: whether they may open, and the program that shows them.

use std::path::{Path, PathBuf};

use serde::Deserialize;

use crate::capture::expand;

pub const X11_PROGRAM: &str = "xwayland-satellite";

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default)]
pub struct X11 {
    pub enabled: bool,
    /// A name on PATH, or a path.
    pub program: String,
}

impl Default for X11 {
    fn default() -> Self {
        Self { enabled: true, program: X11_PROGRAM.into() }
    }
}

impl X11 {
    /// What to run, and what was wrong with it.
    pub fn program(&self, home: &Path) -> (PathBuf, Option<String>) {
        match self.program.trim() {
            "" => (X11_PROGRAM.into(), Some(format!("[x11] program is empty; using {X11_PROGRAM}"))),
            path if path.contains('/') => (expand(path, home), None),
            name => (name.into(), None),
        }
    }
}

#[cfg(test)]
#[path = "tests/x11.rs"]
mod tests;
