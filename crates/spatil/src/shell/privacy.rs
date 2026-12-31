//! The privacy rows and light from PipeWire's users, their Stop, and flying to the app's window.

use hecs::Entity;
use smithay::reexports::wayland_server::Resource;
use smithay::wayland::compositor::with_states;
use smithay::wayland::shell::xdg::XdgToplevelSurfaceData;
use spatil_services::pipewire::{self, Mute, PrivacyKind, PrivacyUser, Request, Target};

use crate::capture::watchers::Watching;
use crate::familiar::sample::PrivacyRow;
use crate::scene::components::WaylandSurface;
use crate::state::SpatilState;

const STOP_HIDES: std::time::Duration = std::time::Duration::from_secs(2);
const ANCESTORS: usize = 16;

/// `pid` and its parents, nearest first: browsers and Electron apps capture from a child process.
pub fn lineage(proc_root: &std::path::Path, pid: u32) -> Vec<u32> {
    let mut out = vec![pid];
    let mut at = pid;
    while out.len() <= ANCESTORS {
        let stat = std::fs::read_to_string(proc_root.join(at.to_string()).join("stat")).unwrap_or_default();
        let ppid = stat.rsplit_once(')').and_then(|(_, rest)| rest.split_whitespace().nth(1)?.parse::<u32>().ok());
        match ppid {
            Some(p) if p > 1 && !out.contains(&p) => {
                out.push(p);
                at = p;
            }
            _ => break,
        }
    }
    out
}

/// "Google Chrome" and `com.google-chrome` both become `googlechrome`.
fn squash(s: &str) -> String {
    s.chars().filter(|c| !matches!(c, ' ' | '-' | '_')).flat_map(char::to_lowercase).collect()
}

fn names_match(app_id: &str, app: &str) -> bool {
    let (id, app) = (squash(app_id.rsplit('.').next().unwrap_or(app_id)), squash(app));
    if id.is_empty() || app.is_empty() {
        return false;
    }
    let (short, long) = if id.len() <= app.len() { (&id, &app) } else { (&app, &id) };
    short.len() >= 3 && long.contains(short.as_str())
}

/// The window to fly to: the client pid of the stream's process or its nearest ancestor, then an
/// app_id that names the application.
pub fn pick_window(windows: &[(Option<u32>, Option<&str>)], pids: &[u32], app: &str) -> Option<usize> {
    let by_pid = pids.iter().find_map(|pid| windows.iter().position(|(p, _)| *p == Some(*pid)));
    by_pid.or_else(|| windows.iter().position(|(_, id)| id.is_some_and(|id| names_match(id, app))))
}

/// Someone a privacy row is about.
enum User {
    Screen(Watching),
    Device(PrivacyUser),
}

impl SpatilState {
    fn live_privacy(&self) -> Vec<PrivacyUser> {
        if self.familiar.sampled {
            return Vec::new();
        }
        let now = std::time::Instant::now();
        let stopped = |u: &PrivacyUser| {
            !u.node_ids.is_empty()
                && u.node_ids.iter().all(|id| self.privacy_stopped.iter().any(|(s, at)| s == id && now.duration_since(*at) < STOP_HIDES))
        };
        let users: Vec<PrivacyUser> =
            self.sound.as_ref().map_or(&[][..], |s| &s.privacy).iter().filter(|u| !stopped(u) && !u.pid.is_some_and(|pid| self.is_recorder(pid))).cloned().collect();
        pipewire::merge_direct_camera(&users, &self.direct_camera)
    }

    /// Who sees your screen first, then who hears and sees you.
    fn live_users(&self) -> Vec<User> {
        let screen = if self.familiar.sampled { Vec::new() } else { self.watching() };
        screen.into_iter().map(User::Screen).chain(self.live_privacy().into_iter().map(User::Device)).collect()
    }

    /// The rows the card shows.
    pub fn privacy_shown(&self) -> Vec<PrivacyRow> {
        let sanitize = spatil_services::sanitize::sanitize;
        let row = |user: User| match user {
            User::Screen(watching) => PrivacyRow {
                does: if watching.whole { "sees your screen" } else { "sees one window" },
                app: sanitize(&watching.app),
                icon: spatil_familiar::finds::SCREEN_ICON,
                stoppable: true,
                silenced: false,
            },
            User::Device(u) => {
                let silenced = self.sound.as_ref().is_some_and(|sound| sound.silenced(&u));
                PrivacyRow { does: u.kind.does(), app: sanitize(&u.app), icon: u.kind.icon(), stoppable: u.kind != PrivacyKind::Camera, silenced }
            }
        };
        self.live_users().into_iter().map(row).collect()
    }

    /// Drives the orb's recording light from the live users.
    pub fn sync_privacy(&mut self) {
        self.familiar.agent.privacy_live = self.recording() || !self.live_users().is_empty();
        self.familiar.messages_wait = self.holds_messages();
    }

    /// Calls each app what its window is called, wherever PipeWire's own word for it is its program's.
    pub(crate) fn name_users(&mut self) {
        let Some(mut sound) = self.sound.take() else { return };
        for user in &mut sound.privacy {
            if let Some(name) = user.pid.and_then(|pid| self.app_with(pid)) {
                user.app = name;
            }
        }
        self.sound = Some(sound);
    }

    /// The app that has a window and runs as `pid`, or began the process that does.
    pub(crate) fn app_with(&mut self, pid: u32) -> Option<String> {
        let pids = lineage(std::path::Path::new("/proc"), pid);
        let windows = self.windows_by_app();
        let named = |pid: &u32| windows.iter().find_map(|(_, of, id)| id.as_ref().filter(|_| *of == Some(*pid)));
        let app_id = pids.iter().find_map(named)?.clone();
        // Without a launcher it has no name of its own, only its id.
        Some(self.app_name(&app_id)).filter(|name| *name != app_id)
    }

    pub fn privacy_stop(&mut self, i: usize) {
        let user = match self.live_users().into_iter().nth(i) {
            Some(User::Screen(watching)) => return self.stop_watching(&watching.ids),
            Some(User::Device(user)) if user.kind == PrivacyKind::Microphone => user,
            _ => return,
        };
        let now = std::time::Instant::now();
        self.privacy_stopped.retain(|(_, at)| now.duration_since(*at) < STOP_HIDES);
        for id in &user.node_ids {
            self.sound_request(Request::SetMute { target: Target::Node(*id), mute: Mute::On });
            self.privacy_stopped.push((*id, now));
        }
        if let Some(sound) = self.sound.as_mut() {
            sound.privacy.retain(|u| !(u.kind == user.kind && u.app == user.app));
        }
        self.sync_privacy();
    }

    pub fn privacy_fly(&mut self, i: usize) {
        let (app, pid) = match self.live_users().into_iter().nth(i) {
            Some(User::Screen(watching)) => (watching.app, watching.pid),
            Some(User::Device(user)) => (user.app, user.pid),
            None => return,
        };
        let windows = self.windows_by_app();
        let keys: Vec<(Option<u32>, Option<&str>)> = windows.iter().map(|(_, pid, id)| (*pid, id.as_deref())).collect();
        let pids = pid.map_or_else(Vec::new, |pid| lineage(std::path::Path::new("/proc"), pid));
        match pick_window(&keys, &pids, &app) {
            Some(index) => {
                let entity = windows[index].0;
                self.familiar.close_orb();
                self.go_to_window(entity);
            }
            None => self.familiar.card_message(format!("{} has no window", spatil_services::sanitize::sanitize(&app))),
        }
    }

    /// Every window with its app's process and id, the last used first.
    fn windows_by_app(&self) -> Vec<(Entity, Option<u32>, Option<String>)> {
        let about = |window: Entity| {
            let id = self.world.get::<&WaylandSurface>(window).ok()?.id.clone();
            let toplevel = self.toplevels.iter().find(|t| t.wl_surface().id() == id)?;
            let surface = toplevel.wl_surface();
            let pid = surface
                .client()
                .and_then(|c| c.get_credentials(&self.display_handle).ok())
                .and_then(|c| u32::try_from(c.pid).ok());
            let app_id = with_states(surface, |states| {
                states.data_map.get::<XdgToplevelSurfaceData>().and_then(|d| d.lock().ok()?.app_id.clone())
            });
            Some((window, pid, app_id.filter(|id| !id.is_empty())))
        };
        self.window_order().into_iter().filter_map(about).collect()
    }
}

#[cfg(test)]
#[path = "../tests/familiar/privacy.rs"]
mod tests;
