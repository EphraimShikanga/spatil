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
        folder(&self.pictures, ("XDG_PICTURES_DIR", "Pictures"), env, user_dirs, home)
    }
}

/// The chosen folder, else `Spatil` in the system's own, by its name there and without one.
fn folder(chosen: &str, (name, usual): (&str, &str), env: Option<&str>, user_dirs: Option<&str>, home: &Path) -> PathBuf {
    let chosen = chosen.trim();
    if !chosen.is_empty() {
        return expand(chosen, home);
    }
    let system = env.map(str::trim).filter(|dir| !dir.is_empty()).map(PathBuf::from);
    let system = system.or_else(|| user_dirs.and_then(|text| user_dir(text, name, home)));
    system.unwrap_or_else(|| home.join(usual)).join("Spatil")
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default)]
pub struct Recording {
    /// The folder for recordings; empty: `Spatil` in the system's Videos folder.
    pub folder: String,
    /// Pictures a second, at most.
    pub fps: u32,
    /// The same, while the processor makes the video.
    pub fps_processor: u32,
    /// `small`, `normal` or `sharp`.
    pub quality: String,
    /// The computer doesn't go to sleep by itself meanwhile.
    pub stay_awake: bool,
}

impl Default for Recording {
    fn default() -> Self {
        Self { folder: String::new(), fps: 60, fps_processor: 30, quality: "normal".into(), stay_awake: true }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Quality {
    Small,
    #[default]
    Normal,
    Sharp,
}

const FPS: std::ops::RangeInclusive<u32> = 15..=60;

impl Recording {
    /// The folder for recordings. `env` is `$XDG_VIDEOS_DIR`, `user_dirs` what `user-dirs.dirs` holds.
    pub fn videos_dir(&self, env: Option<&str>, user_dirs: Option<&str>, home: &Path) -> PathBuf {
        folder(&self.folder, ("XDG_VIDEOS_DIR", "Videos"), env, user_dirs, home)
    }

    pub fn quality_mode(&self) -> (Quality, Option<String>) {
        match self.quality.trim().to_ascii_lowercase().as_str() {
            "small" => (Quality::Small, None),
            "normal" => (Quality::Normal, None),
            "sharp" => (Quality::Sharp, None),
            other => (Quality::Normal, Some(format!("[recording] quality = {other:?} is not small, normal or sharp; using normal"))),
        }
    }

    /// Itself with every number in its range, and what was not.
    pub fn checked(&self) -> (Self, Vec<String>) {
        let (mut fit, mut errors) = (self.clone(), Vec::new());
        for (name, value) in [("fps", &mut fit.fps), ("fps_processor", &mut fit.fps_processor)] {
            let near = (*value).clamp(*FPS.start(), *FPS.end());
            if near != *value {
                errors.push(format!("[recording] {name} = {value} is not from {} to {}; using {near}", FPS.start(), FPS.end()));
                *value = near;
            }
        }
        errors.extend(self.quality_mode().1);
        (fit, errors)
    }
}

/// `~/x`, `$HOME/x` and `x` are all in the home folder.
pub(crate) fn expand(path: &str, home: &Path) -> PathBuf {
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
    pub recording: RecordingState,
}

/// What the panel's other side was last set to.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(default)]
pub struct RecordingState {
    /// `window`, `area` or `view`.
    pub target: String,
    pub delay_s: u32,
    pub cursor: bool,
    /// `none`, `computer`, `microphone` or `both`.
    pub sound: String,
    /// A key has started one before.
    pub by_key: bool,
    /// They know that the processor makes the videos here.
    pub told_processor: bool,
    /// The processor made the last one.
    pub by_processor: bool,
}

impl Default for RecordingState {
    fn default() -> Self {
        Self { target: "view".into(), delay_s: 0, cursor: true, sound: "computer".into(), by_key: false, told_processor: false, by_processor: false }
    }
}

impl Default for CaptureState {
    fn default() -> Self {
        Self { target: "window".into(), delay_s: 0, cursor: false, clipboard: true, area: None, recording: RecordingState::default() }
    }
}

#[cfg(test)]
#[path = "tests/capture.rs"]
mod tests;
