//! The lid and tablet-mode switches.

use crate::config::{Action, Session};
use crate::ipc::protocol::SpatilEvent;
use crate::state::SpatilState;

impl SpatilState {
    pub fn dispatch_lid(&mut self, closed: bool) {
        self.lid_closed = closed;
        tracing::info!("lid {}", if closed { "closed" } else { "opened" });
        self.broadcast_event(&SpatilEvent::with_data("lid", serde_json::json!({ "closed": closed })));
        let (key, value) = if closed {
            ("on_lid_close", self.config.session.on_lid_close.clone())
        } else {
            ("on_lid_open", self.config.session.on_lid_open.clone())
        };
        if let Ok(Some(action)) = Session::lid_action(key, &value) {
            self.run_lid_action(action);
        }
    }

    pub fn dispatch_tablet_mode(&mut self, on: bool) {
        self.broadcast_event(&SpatilEvent::with_data("tablet_mode", serde_json::json!({ "on": on })));
    }

    /// Reports unparsable lid actions when they are loaded.
    pub fn load_lid_actions(&self, session: &Session, initial: bool) {
        for (key, value, old) in [
            ("on_lid_close", &session.on_lid_close, &self.config.session.on_lid_close),
            ("on_lid_open", &session.on_lid_open, &self.config.session.on_lid_open),
        ] {
            if (initial || value != old)
                && let Err(error) = Session::lid_action(key, value)
            {
                tracing::warn!("{error}");
            }
        }
    }

    fn run_lid_action(&mut self, action: Action) {
        if lid_action_allowed(&action, self.session_locked()) {
            self.run_action(action);
        } else {
            tracing::debug!("lid action {action:?} dropped");
        }
    }
}

/// Familiar's talk key and the switcher need a held key, which a lid never has; while locked
/// only actions that leave the world alone run.
fn lid_action_allowed(action: &Action, locked: bool) -> bool {
    match action {
        Action::Familiar | Action::FocusNext | Action::FocusPrev => false,
        Action::Exec(_)
        | Action::Hook(_)
        | Action::Lock
        | Action::Volume(_)
        | Action::VolumeMute
        | Action::MicMute
        | Action::Brightness(_)
        | Action::Media(_) => true,
        _ => !locked,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::keybindings::Adjust;

    #[test]
    fn locked_lid_actions_leave_the_world_alone() {
        assert!(lid_action_allowed(&Action::Lock, true));
        assert!(lid_action_allowed(&Action::Exec("x".into()), true));
        assert!(lid_action_allowed(&Action::Brightness(Adjust::Increase), true));
        assert!(!lid_action_allowed(&Action::ResetView, true));
        assert!(lid_action_allowed(&Action::ResetView, false));
        assert!(!lid_action_allowed(&Action::Familiar, false));
        assert!(!lid_action_allowed(&Action::FocusNext, false));
    }
}
