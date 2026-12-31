use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::{CaptureState, Habits};

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct SessionState {
    pub shell: ShellState,
    pub hints: Hints,
    pub capture: CaptureState,
}

/// What a newcomer has been shown, and no longer needs to be.
#[derive(Debug, Clone, Default, PartialEq, Deserialize, Serialize)]
#[serde(default)]
pub struct Hints {
    /// How often the way out of a window that fills the screen was shown.
    pub step_back_shown: u8,
    /// They have used it.
    pub stepped_back: bool,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct ShellState {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub orb_corner: Option<String>,
    /// The output the orb was left on.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub orb_output: Option<String>,
    /// The apps pinned in the drawer, by the name of their desktop file, in the order they were.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub pinned_apps: Vec<String>,
    /// How much each app is picked in the drawer.
    #[serde(skip_serializing_if = "Habits::is_empty")]
    pub picked_apps: Habits,
}

impl SessionState {
    pub fn path() -> Option<PathBuf> {
        dirs::state_dir().map(|dir| dir.join("spatil").join("state.toml"))
    }

    pub fn load() -> Self {
        let Some(path) = Self::path() else {
            return Self::default();
        };
        let raw = match std::fs::read_to_string(&path) {
            Ok(raw) => raw,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Self::default(),
            Err(err) => {
                tracing::warn!("could not read {}: {err}", path.display());
                return Self::default();
            }
        };
        match Self::read(&raw) {
            Ok(state) => state,
            Err(err) => {
                tracing::warn!("ignoring malformed {}: {err}", path.display());
                Self::default()
            }
        }
    }

    fn read(raw: &str) -> Result<Self, toml::de::Error> {
        let mut table = toml::from_str(raw)?;
        crate::old_names::rename(&mut table);
        toml::Value::Table(table).try_into()
    }

    pub fn save(&self) {
        let Some(path) = Self::path() else {
            tracing::warn!("no state directory available; session state not saved");
            return;
        };
        let body = match toml::to_string(self) {
            Ok(body) => body,
            Err(err) => {
                tracing::warn!("could not serialize session state: {err}");
                return;
            }
        };
        if let Some(parent) = path.parent()
            && let Err(err) = std::fs::create_dir_all(parent)
        {
            tracing::warn!("could not create {}: {err}", parent.display());
            return;
        }
        let header = "# Written by Spatil. Safe to delete: removing it restores the\n\
                      # corresponding values from spatil.toml.\n";
        if let Err(err) = std::fs::write(&path, format!("{header}{body}")) {
            tracing::warn!("could not write {}: {err}", path.display());
        }
    }
}

#[cfg(test)]
#[path = "tests/state.rs"]
mod tests;
