//! Another desktop has the screen, and Spatil gets it back.

use crate::backend::BackendState;
use crate::shell::output_power::PowerCause;
use crate::state::SpatilState;

impl SpatilState {
    /// Another desktop has the screen: nothing is drawn, and no input comes.
    pub fn in_background(&self) -> bool {
        !self.backend.active()
    }

    /// Another desktop has just taken the screen, and the backend is no longer active.
    pub fn gone_to_background(&mut self) {
        self.confirm_unseen_lock();
    }

    /// The screen is ours again, and the backend is already active. It counts as input, so the
    /// idle stages start from zero.
    pub fn back_in_front(&mut self) {
        self.wake("back in front");
        self.cover_until_locked();
        self.handle_connector_hotplug();
        if self.screen_off() {
            self.set_output_power(true, PowerCause::Session);
        } else {
            self.restart_scanout();
        }
        self.note_input();
    }

    /// Plays another desktop taking the screen, or giving it back.
    pub fn debug_background(&mut self, on: bool) {
        self.wake("back in front");
        let BackendState::Nested { away, .. } = &mut self.backend else {
            return tracing::warn!("debug_background is nested only");
        };
        if std::mem::replace(away, on) == on {
            return;
        }
        tracing::info!("nested: {}", if on { "in the background" } else { "back in front" });
        if on {
            self.stop_travelling();
            self.release_keys(|_| true);
            self.borrow_focus(false);
            self.gone_to_background();
        } else {
            let focused = self.outputs.iter().any(|o| o.target.nested().is_some_and(|t| t.window.has_focus()));
            self.borrow_focus(focused);
            self.back_in_front();
        }
    }
}
