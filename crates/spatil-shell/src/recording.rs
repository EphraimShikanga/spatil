//! A recording that runs, in words.

use crate::sample::CaptureTarget;
use crate::signs::MICROPHONE_OFF;

#[derive(Debug, Clone, PartialEq)]
pub struct Running {
    pub target: CaptureTarget,
    pub microphone: bool,
    /// The microphone is muted, so there is nothing of it in the recording.
    pub silenced: bool,
    /// None: the first picture isn't there yet.
    pub seconds: Option<u64>,
    /// It was stopped, and its file is being finished.
    pub saving: bool,
    /// What went wrong without ending it.
    pub trouble: Option<String>,
}

/// "0:07", "12:30", "1:02:03".
pub fn length(seconds: u64) -> String {
    let (h, m, s) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    if h > 0 { format!("{h}:{m:02}:{s:02}") } else { format!("{m}:{s:02}") }
}

impl Running {
    pub fn says(&self) -> String {
        let what = match self.target {
            CaptureTarget::Window => "one window",
            CaptureTarget::Area => "part of your screen",
            CaptureTarget::Workspace | CaptureTarget::View => "your screen",
        };
        match self.seconds {
            _ if self.saving => "Saving the recording".into(),
            None => format!("Starting to record {what}"),
            Some(seconds) => format!("Recording {what} · {}", length(seconds)),
        }
    }

    /// The line under it.
    pub fn adds(&self) -> Option<String> {
        if self.saving {
            return None;
        }
        self.trouble.clone().or_else(|| self.microphone.then(|| if self.silenced { MICROPHONE_OFF } else { "Your microphone is on" }.into()))
    }
}

#[cfg(test)]
#[path = "tests/recording.rs"]
mod tests;
