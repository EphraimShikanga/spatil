//! Idle on the orb: the kept-awake rim and its tooltip, and the dim's countdown.

use crate::Familiar;
use crate::level::{LevelContent, LevelValue};

/// What the dim leads to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IdleNext {
    Lock,
    ScreenOff,
    Sleep,
}

/// The dim's countdown: the next stage, when it comes on the host's clock, and the dim's length.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct IdleCountdown {
    pub next: IdleNext,
    pub ends_ms: f64,
    pub length_ms: f64,
}

impl IdleCountdown {
    pub fn left_ms(&self, now_ms: f64) -> f64 {
        (self.ends_ms - now_ms).max(0.0)
    }

    /// The dial's level: the share of the dim still to go.
    pub fn level(&self, now_ms: f64) -> f32 {
        (self.left_ms(now_ms) / self.length_ms.max(1.0)).clamp(0.0, 1.0) as f32
    }
}

/// Whole seconds, rounded up: "0:28", "4:30".
pub fn mss(seconds: f64) -> String {
    let s = seconds.max(0.0).ceil() as u64;
    format!("{}:{:02}", s / 60, s % 60)
}

/// Level's strip for the countdown: the next stage's glyph and title, "Move to stay", m:ss.
pub fn countdown_content(countdown: &IdleCountdown, now_ms: f64) -> LevelContent {
    let (icon, title) = match countdown.next {
        IdleNext::Lock => ("idle-lock", "Locking soon"),
        IdleNext::ScreenOff => ("idle-screen-off", "Screen off soon"),
        IdleNext::Sleep => ("idle-sleep", "Sleeping soon"),
    };
    LevelContent {
        icon,
        title: title.to_string(),
        device: "Move to stay".to_string(),
        value: LevelValue::Countdown(mss(countdown.left_ms(now_ms) / 1000.0)),
        dial: Some(countdown.level(now_ms)),
        muted: false,
    }
}

/// "Kept awake by you, Firefox": you first, then each app once, in the order given.
pub fn kept_awake_text(by_you: bool, apps: &[String]) -> Option<String> {
    let mut holders: Vec<&str> = Vec::new();
    if by_you {
        holders.push("you");
    }
    for app in apps {
        if !holders.contains(&app.as_str()) {
            holders.push(app);
        }
    }
    (!holders.is_empty()).then(|| format!("Kept awake by {}", holders.join(", ")))
}

impl Familiar {
    /// Keep awake is on, or an app's idle inhibitor counts.
    pub fn kept_awake(&self) -> bool {
        self.card.keep_awake || !self.kept_by.is_empty()
    }

    pub fn kept_awake_tooltip(&self) -> String {
        kept_awake_text(self.card.keep_awake, &self.kept_by).unwrap_or_default()
    }
}

#[cfg(test)]
#[path = "tests/idle.rs"]
mod tests;
