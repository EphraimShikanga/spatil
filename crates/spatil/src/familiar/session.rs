//! logind for the Power panel: dry-run, Can* gating, session actions, Keep awake and lock signals.

use smithay::reexports::calloop::channel::{Event, channel};
use spatil_services::logind::{self, Action, DryRunLog, Gates, LogindEvent, LogindRequest};

pub use spatil_familiar::system::SessionCommand;

use crate::familiar::sample::SessionAction;
use crate::state::SpatilState;

#[derive(Debug, Default)]
pub struct Logind {
    pub requests: Option<std::sync::mpsc::Sender<LogindRequest>>,
    pub dry_run: DryRunLog,
    /// None until logind answers, and while it is unavailable.
    pub gates: Option<Gates>,
    /// PrepareForSleep(true) arrived; SleepLocked goes out once the lock is up.
    pub sleep_pending: bool,
    /// The confirm row's running-command sentence, read when the row opened.
    pub running: Option<String>,
    /// When PrepareForSleep(true) arrived, for the time asleep.
    pub asleep_since: Option<std::time::SystemTime>,
}

/// The logind action behind a command; Lock is local (`lock_command`), never LockSession.
pub fn action(command: SessionCommand) -> Option<Action> {
    match command {
        SessionCommand::Lock => None,
        SessionCommand::Sleep => Some(Action::Suspend),
        SessionCommand::Row(SessionAction::LogOut) => Some(Action::TerminateSession),
        SessionCommand::Row(SessionAction::Restart) => Some(Action::Reboot),
        SessionCommand::Row(SessionAction::ShutDown) => Some(Action::PowerOff),
    }
}

/// Nested (winit) always dry-runs; `SPATIL_SESSION_DRY_RUN=1` forces it on DRM.
pub fn dry_run_now() -> bool {
    let nested = crate::backend::select() == crate::backend::Backend::Winit;
    logind::dry_run(nested, std::env::var("SPATIL_SESSION_DRY_RUN").ok().as_deref())
}

pub fn init_logind(state: &mut SpatilState) {
    let (tx, rx) = channel::<LogindEvent>();
    let inserted = state.loop_handle.insert_source(rx, |event, _, state: &mut SpatilState| {
        if let Event::Msg(event) = event {
            state.logind_event(event);
        }
    });
    if let Err(err) = inserted {
        tracing::warn!("could not insert the logind event source: {err}");
        return;
    }
    let config = logind::Config {
        dry_run: state.logind.dry_run.dry_run,
        lock_before_sleep: state.config.session.lock_before_sleep,
        power_key: state.power_key_menu(&state.config),
        lid_switch: state.lid_inhibitor_wanted(),
    };
    state.lid_inhibitor = config.lid_switch;
    state.logind.requests = logind::spawn(config, tx);
}

impl SpatilState {
    pub(crate) fn logind_send(&self, request: LogindRequest) {
        if let Some(requests) = self.logind.requests.as_ref() {
            let _ = requests.send(request);
        }
    }

    /// Called by the lock code whenever the lock phase flips.
    pub fn logind_lock_changed(&mut self, locked: bool) {
        self.logind_send(LogindRequest::LockedHint(locked));
        if locked && std::mem::take(&mut self.logind.sleep_pending) {
            self.logind_send(LogindRequest::SleepLocked);
        }
    }

    fn logind_event(&mut self, event: LogindEvent) {
        let nested = self.nested();
        match event {
            LogindEvent::Unavailable => self.logind.gates = None,
            LogindEvent::Gates(gates) => self.logind.gates = Some(gates),
            // Nested, these are about the host's session, whose own lock covers the window.
            LogindEvent::Lock if nested => tracing::info!("nested: the host locks itself; not locking"),
            LogindEvent::PrepareForSleep(true) if nested => self.going_to_sleep(),
            LogindEvent::Lock => self.lock_session(),
            LogindEvent::Unlock => self.unlock_session(),
            LogindEvent::PrepareForSleep(true) => {
                self.going_to_sleep();
                if !self.config.session.lock_before_sleep {
                    self.logind.sleep_pending = false;
                } else if self.session_lock.phase.is_held() {
                    self.logind_send(LogindRequest::SleepLocked);
                } else {
                    self.logind.sleep_pending = true;
                    self.lock_session();
                }
            }
            LogindEvent::PrepareForSleep(false) => {
                if std::mem::take(&mut self.logind.sleep_pending) {
                    tracing::warn!("the computer slept before the lock screen was up; the session was NOT locked");
                }
                self.resume();
            }
            // The toggle is the user's wish: Spatil's own idle hold works without logind's inhibitor.
            LogindEvent::KeepAwake(held) => {
                if !held && self.familiar.card.keep_awake {
                    tracing::warn!("keep awake: no logind inhibitor; only Spatil's own idle hold applies");
                }
            }
            // Never under dry-run: nothing reaches logind there, so no Done comes back.
            LogindEvent::Done(Action::TerminateSession) => self.should_quit = true,
            LogindEvent::Done(_) => {}
            LogindEvent::Failed(_, note) => self.familiar.card_message(note),
        }
    }

    /// The Session panel's and IPC `familiar_session`'s one path (no Can* gating here).
    pub fn session_command(&mut self, command: SessionCommand) {
        let Some(action) = action(command) else { return self.lock_session() };
        if self.logind.dry_run.intercept(action) {
            return;
        }
        if self.logind.requests.is_none() {
            return self.familiar.card_message(logind::failure_note(action, None));
        }
        self.logind_send(LogindRequest::Perform(action));
    }

    /// Whether the power key is Spatil's: "menu", and a card to open.
    pub fn power_key_menu(&self, config: &spatil_config::SpatilConfig) -> bool {
        config.shell.familiar_enabled && config.session.power_key_mode().0 == spatil_config::PowerKey::Menu
    }

    /// Reports a bad mode when it is loaded, and takes or drops the inhibitor when it changes.
    pub fn load_power_key(&mut self, config: &spatil_config::SpatilConfig, initial: bool) {
        if initial || config.session.power_key != self.config.session.power_key {
            if let Some(error) = config.session.power_key_mode().1 {
                tracing::warn!("{error}");
            }
        }
        let (now, before) = (self.power_key_menu(config), self.power_key_menu(&self.config));
        if !initial && now != before {
            self.logind_send(LogindRequest::PowerKey(now));
        }
    }

    /// XF86PowerOff in "menu" mode: the Session panel, or closed if it is already showing.
    pub fn power_key_pressed(&mut self) {
        use crate::familiar::card::Panel;
        if self.session_locked() {
            return self.session_command(SessionCommand::Sleep);
        }
        self.familiar_do(|f| {
            if f.orb_expanded() && f.card.top() == Panel::Session {
                return f.close_orb();
            }
            if !f.orb_expanded() {
                f.open_orb();
            }
            f.card_push(Panel::Session);
            f.card.power_opened = true;
        });
    }

    pub fn set_keep_awake(&mut self, on: bool) {
        self.familiar.card.keep_awake = on;
        self.logind_send(LogindRequest::KeepAwake(on));
    }

    /// Reads the running-command sentence once, as a confirm row opens.
    pub fn read_running_commands(&mut self) {
        let mut pids = Vec::new();
        let mut names = Vec::new();
        for (pid, app_id) in self.window_clients() {
            pids.push(pid);
            names.push((pid, app_id));
        }
        let running = spatil_services::running::running(std::path::Path::new("/proc"), &pids);
        let apps: Vec<String> = running
            .iter()
            .filter_map(|pid| names.iter().find(|(p, _)| p == pid))
            .map(|(_, app_id)| spatil_services::running::app_label(app_id.as_deref()))
            .collect();
        self.logind.running = spatil_services::running::sentence(&apps);
    }

    pub fn session_report(&self) -> serde_json::Value {
        serde_json::json!({
            "dry_run": self.logind.dry_run.dry_run,
            "dry_run_actions": self.logind.dry_run.actions,
            "gates": self.logind.gates.map(|g| serde_json::json!({
                "sleep": g.sleep, "log_out": g.log_out, "restart": g.restart, "shut_down": g.shut_down,
            })),
            "keep_awake": self.familiar.card.keep_awake,
            "power_key": if self.power_key_menu(&self.config) { "menu" } else { "logind" },
            "lid_closed": self.lid_closed,
            "lid_close": self.config.session.lid_close_mode().0.as_str(),
            "lid_close_docked": self.lid_close_docked_mode().as_str(),
            "lid_inhibited": self.lid_inhibitor,
            "docked": self.outputs.docked(),
            "parked": self.outputs.parked.as_ref().map(|p| p.info.name.clone()),
        })
    }

    fn window_clients(&self) -> Vec<(u32, Option<String>)> {
        use smithay::reexports::wayland_server::Resource;
        use smithay::wayland::compositor::with_states;
        use smithay::wayland::shell::xdg::XdgToplevelSurfaceData;
        self.toplevels
            .iter()
            .filter_map(|t| {
                let surface = t.wl_surface();
                let pid = surface.client()?.get_credentials(&self.display_handle).ok()?.pid;
                let app_id = with_states(surface, |states| {
                    states.data_map.get::<XdgToplevelSurfaceData>().and_then(|d| d.lock().ok()?.app_id.clone())
                });
                Some((u32::try_from(pid).ok()?, app_id))
            })
            .collect()
    }
}

#[cfg(test)]
#[path = "../tests/familiar/session.rs"]
mod tests;
