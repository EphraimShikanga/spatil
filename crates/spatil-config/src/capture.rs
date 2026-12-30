//! Where pictures go, and what the Capture panel was last set to.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default)]
pub struct Capture {
    /// The folder for pictures; empty: `Spatil` in the system's Pictures folder.
    pub pictures: String,
    /// Messages wait while an app sees a whole screen.
    pub hold_messages: bool,
    /// An app may see the same screen again without asking.
    pub share_again: bool,
}

impl Default for Capture {
    fn default() -> Self {
        Self { pictures: String::new(), hold_messages: true, share_again: false }
    }
}

impl Capture {
    /// The folder for pictures. `env` is `$XDG_PICTURES_DIR`, `user_dirs` what `user-dirs.dirs` holds.
    pub fn pictures_dir(&self, env: Option<&str>, user_dirs: Option<&str>, home: &Path) -> PathBuf {
        let chosen = self.pictures.trim();
        if !chosen.is_empty() {
            return expand(chosen, home);
        }
        let system = env.map(str::trim).filter(|dir| !dir.is_empty()).map(PathBuf::from);
        let system = system.or_else(|| user_dirs.and_then(|text| user_dir(text, "XDG_PICTURES_DIR", home)));
        system.unwrap_or_else(|| home.join("Pictures")).join("Spatil")
    }
}

/// `~/x`, `$HOME/x` and `x` are all in the home folder.
fn expand(path: &str, home: &Path) -> PathBuf {
    let in_home = path.strip_prefix("~/").or_else(|| path.strip_prefix("$HOME/"));
    match in_home {
        Some(rest) => home.join(rest),
        None if path == "~" || path == "$HOME" => home.to_path_buf(),
        None => home.join(path),
    }
}

/// `NAME="$HOME/Bilder"` from `user-dirs.dirs`. The home folder itself means that there is none.
fn user_dir(text: &str, name: &str, home: &Path) -> Option<PathBuf> {
    let value = text.lines().rev().find_map(|line| line.trim().strip_prefix(name)?.trim_start().strip_prefix('='))?;
    let value = value.trim().trim_matches('"').trim_end_matches('/');
    let dir = expand(value, home);
    (!value.is_empty() && dir != home).then_some(dir)
}

/// What the Capture panel was last set to.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(default)]
pub struct CaptureState {
    /// `window`, `area`, `workspace` or `view`.
    pub target: String,
    pub delay_s: u32,
    pub cursor: bool,
    pub clipboard: bool,
    /// The last area, `[x, y, w, h]` in its screen's pixels.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub area: Option<[u32; 4]>,
}

impl Default for CaptureState {
    fn default() -> Self {
        Self { target: "window".into(), delay_s: 0, cursor: false, clipboard: true, area: None }
    }
}

#[cfg(test)]
#[path = "tests/capture.rs"]
mod tests;
