//! logind for the Power panel: dry-run, Can* gating, session actions, Keep awake and lock signals.

use smithay::reexports::calloop::channel::{Event, channel};
use spatil_services::logind::{self, Action, DryRunLog, Gates, LogindEvent, LogindRequest};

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
}

/// What the Session panel and IPC `familiar_session` can ask for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionCommand {
    Lock,
    Sleep,
    Row(SessionAction),
}

impl SessionCommand {
    pub fn parse(name: &str) -> Option<Self> {
        Some(match name {
            "lock" => Self::Lock,
            "sleep" => Self::Sleep,
            "logout" => Self::Row(SessionAction::LogOut),
            "restart" => Self::Row(SessionAction::Restart),
            "shutdown" => Self::Row(SessionAction::ShutDown),
            _ => return None,
        })
    }

    /// The logind action behind it; Lock is local (`lock_command`), never LockSession.
    pub fn action(self) -> Option<Action> {
        match self {
            Self::Lock => None,
            Self::Sleep => Some(Action::Suspend),
            Self::Row(SessionAction::LogOut) => Some(Action::TerminateSession),
            Self::Row(SessionAction::Restart) => Some(Action::Reboot),
            Self::Row(SessionAction::ShutDown) => Some(Action::PowerOff),
        }
    }
}

/// Whether logind's gates allow a command; Lock always works.
pub fn gated(gates: Option<&Gates>, command: SessionCommand) -> bool {
    let Some(g) = gates else { return command == SessionCommand::Lock };
    match command {
        SessionCommand::Lock => true,
        SessionCommand::Sleep => g.sleep,
        SessionCommand::Row(SessionAction::LogOut) => g.log_out,
        SessionCommand::Row(SessionAction::Restart) => g.restart,
        SessionCommand::Row(SessionAction::ShutDown) => g.shut_down,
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
    };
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
        match event {
            LogindEvent::Unavailable => self.logind.gates = None,
            LogindEvent::Gates(gates) => self.logind.gates = Some(gates),
            LogindEvent::Lock => self.lock_session(),
            LogindEvent::Unlock => self.unlock_session(),
            LogindEvent::PrepareForSleep(true) if self.config.session.lock_before_sleep => {
                if self.session_locked() {
                    self.logind_send(LogindRequest::SleepLocked);
                } else {
                    self.logind.sleep_pending = true;
                    self.lock_session();
                }
            }
            LogindEvent::PrepareForSleep(_) => self.logind.sleep_pending = false,
            // The toggle is the user's wish: Spatil's own idle hold works without logind's inhibitor.
            LogindEvent::KeepAwake(held) => {
                if !held && self.card.keep_awake {
                    tracing::warn!("keep awake: no logind inhibitor; only Spatil's own idle hold applies");
                }
            }
            // Never under dry-run: nothing reaches logind there, so no Done comes back.
            LogindEvent::Done(Action::TerminateSession) => self.should_quit = true,
            LogindEvent::Done(_) => {}
            LogindEvent::Failed(_, note) => self.card_message(note),
        }
    }

    /// The Session panel's and IPC `familiar_session`'s one path (no Can* gating here).
    pub fn session_command(&mut self, command: SessionCommand) {
        let Some(action) = command.action() else { return self.lock_session() };
        if self.logind.dry_run.intercept(action) {
            return;
        }
        if self.logind.requests.is_none() {
            return self.card_message(logind::failure_note(action, None));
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
        if self.orb_expanded() && self.card.top() == Panel::Session {
            return self.close_orb();
        }
        if !self.orb_expanded() {
            self.open_orb();
        }
        self.card_push(Panel::Session);
        self.card.power_opened = true;
    }

    pub fn keep_awake_toggled(&mut self) {
        self.card.keep_awake = !self.card.keep_awake;
        self.logind_send(LogindRequest::KeepAwake(self.card.keep_awake));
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
            "keep_awake": self.card.keep_awake,
            "power_key": if self.power_key_menu(&self.config) { "menu" } else { "logind" },
            "lid_closed": self.lid_closed,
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
mod tests {
    use super::*;

    #[test]
    fn ipc_names_map_to_the_panel_commands() {
        assert_eq!(SessionCommand::parse("lock"), Some(SessionCommand::Lock));
        assert_eq!(SessionCommand::parse("logout").and_then(SessionCommand::action), Some(Action::TerminateSession));
        assert_eq!(SessionCommand::parse("restart").and_then(SessionCommand::action), Some(Action::Reboot));
        assert_eq!(SessionCommand::parse("shutdown").and_then(SessionCommand::action), Some(Action::PowerOff));
        assert_eq!(SessionCommand::parse("sleep").and_then(SessionCommand::action), Some(Action::Suspend));
        assert_eq!(SessionCommand::Lock.action(), None, "Lock runs lock_command, never LockSession");
        assert_eq!(SessionCommand::parse("reboot"), None);
    }

    #[test]
    fn lock_always_works_and_the_rest_follow_can() {
        let g = Gates { sleep: false, log_out: true, restart: true, shut_down: false };
        assert!(gated(Some(&g), SessionCommand::Lock));
        assert!(!gated(Some(&g), SessionCommand::Sleep));
        assert!(gated(Some(&g), SessionCommand::Row(SessionAction::LogOut)));
        assert!(!gated(Some(&g), SessionCommand::Row(SessionAction::ShutDown)));
        assert!(gated(None, SessionCommand::Lock), "no logind: Lock still works");
        assert!(!gated(None, SessionCommand::Row(SessionAction::Restart)));
    }
}
