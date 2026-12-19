//! Idle on the orb: the kept-awake rim and its tooltip.

use crate::Familiar;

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
