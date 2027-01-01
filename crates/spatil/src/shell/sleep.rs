//! Sleep and the lid: what closing the lid does, and coming back from suspend.

use std::time::{Duration, SystemTime};

use spatil_config::LidClose;

use crate::shell::output_power::PowerCause;
use crate::state::SpatilState;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LidAct {
    Lock,
    ScreenOff,
}

/// What Spatil does when the lid closes; under "suspend", logind does it.
pub fn lid_close_acts(mode: LidClose) -> &'static [LidAct] {
    match mode {
        LidClose::Suspend | LidClose::Ignore => &[],
        LidClose::Lock => &[LidAct::Lock, LidAct::ScreenOff],
        LidClose::ScreenOff => &[LidAct::ScreenOff],
    }
}

/// Whether Spatil holds logind's lid-switch inhibitor.
pub fn lid_inhibited(mode: LidClose) -> bool {
    mode != LidClose::Suspend
}

/// "1h 02m", "12m 05s", "40s".
pub fn asleep_text(asleep: Duration) -> String {
    let s = asleep.as_secs();
    match (s / 3600, s / 60 % 60, s % 60) {
        (0, 0, s) => format!("{s}s"),
        (0, m, s) => format!("{m}m {s:02}s"),
        (h, m, _) => format!("{h}h {m:02}m"),
    }
}

impl SpatilState {
    pub fn lid_close_mode(&self) -> LidClose {
        self.config.session.lid_close_mode().0
    }

    /// Reports a bad mode when it is loaded; the inhibitor follows once the config is in.
    pub fn load_lid_close(&mut self, config: &spatil_config::SpatilConfig, initial: bool) {
        let (_, error) = config.session.lid_close_mode();
        if (initial || config.session.lid_close != self.config.session.lid_close)
            && let Some(error) = error
        {
            tracing::warn!("{error}");
        }
        if let (true, Some(error)) = (
            initial || config.session.lid_close_docked != self.config.session.lid_close_docked,
            config.session.lid_close_docked_mode().1,
        ) {
            tracing::warn!("{error}");
        }
    }

    pub fn lid_closed_acts(&mut self) {
        for act in lid_close_acts(self.lid_close_mode()) {
            match act {
                LidAct::Lock if !self.session_locked() => self.lock_session(),
                LidAct::Lock => {}
                LidAct::ScreenOff if self.in_background() => {}
                LidAct::ScreenOff => self.set_output_power(false, PowerCause::Lid),
            }
        }
    }

    pub fn going_to_sleep(&mut self) {
        self.logind.asleep_since = Some(SystemTime::now());
    }

    /// PrepareForSleep(false): the display, backlight and connector re-read, and the screen on.
    pub fn resume(&mut self) {
        self.ask_again_after_sleep();
        // CLOCK_MONOTONIC stops during suspend; the wall clock doesn't.
        let asleep = self.logind.asleep_since.take().and_then(|t| t.elapsed().ok());
        self.handle_connector_hotplug();
        self.drm_resume_reset();
        if self.screen_off() {
            self.set_output_power(true, PowerCause::Resume);
        } else {
            self.restart_scanout();
        }
        if let Some(backlight) = self.backlight.as_ref() {
            backlight.request_read();
        }
        // Someone woke it: the idle stages start again, so the locked screen goes off later.
        self.note_input();
        match asleep {
            Some(asleep) => tracing::info!("resumed after {} asleep", asleep_text(asleep)),
            None => tracing::info!("resumed"),
        }
    }
}

#[cfg(test)]
#[path = "../tests/shell/sleep.rs"]
mod tests;
