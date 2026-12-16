//! The privacy rows and light from PipeWire's users, their Stop, and flying to the app's window.

use hecs::Entity;
use smithay::reexports::wayland_server::Resource;
use smithay::wayland::compositor::with_states;
use smithay::wayland::shell::xdg::XdgToplevelSurfaceData;

use crate::familiar::sample::PrivacyRow;
use crate::services::pipewire::{self, Mute, PrivacyKind, PrivacyUser, Request, Target};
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

impl SpatilState {
    fn live_privacy(&self) -> Vec<PrivacyUser> {
        if self.fixture.is_some() {
            return Vec::new();
        }
        let now = std::time::Instant::now();
        let stopped = |u: &PrivacyUser| {
            !u.node_ids.is_empty()
                && u.node_ids.iter().all(|id| self.privacy_stopped.iter().any(|(s, at)| s == id && now.duration_since(*at) < STOP_HIDES))
        };
        let users: Vec<PrivacyUser> =
            self.sound.as_ref().map_or(&[][..], |s| &s.privacy).iter().filter(|u| !stopped(u)).cloned().collect();
        pipewire::merge_direct_camera(&users, &self.direct_camera)
    }

    /// The rows the card shows: the demo's while stage 1's IPC override is on, else the live users.
    pub fn privacy_shown(&self) -> Vec<(PrivacyRow, Option<PrivacyUser>)> {
        if self.agent.privacy {
            return self.demo.privacy.iter().map(|r| (r.clone(), None)).collect();
        }
        self.live_privacy()
            .into_iter()
            .map(|u| (PrivacyRow { what: u.kind.what().to_string(), app: crate::services::sanitize::sanitize(&u.app), icon: u.kind.icon() }, Some(u)))
            .collect()
    }

    pub fn privacy_rows(&self) -> usize {
        self.privacy_shown().len()
    }

    /// Drives the orb's recording light from the live users.
    pub fn sync_privacy(&mut self) {
        self.agent.privacy_live = !self.live_privacy().is_empty();
    }

    pub fn privacy_stop(&mut self, i: usize) {
        let shown = self.privacy_shown();
        match shown.get(i) {
            None => {}
            Some((_, None)) => {
                if self.demo.stop_privacy(i) {
                    self.agent.privacy = false;
                }
            }
            Some((_, Some(user))) if user.kind == PrivacyKind::Microphone => {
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
            Some(_) => {}
        }
    }

    pub fn privacy_fly(&mut self, i: usize) {
        let Some((row, user)) = self.privacy_shown().into_iter().nth(i) else {
            return;
        };
        let Some(user) = user else {
            crate::familiar::sample::log(&format!("fly to {}", row.app));
            return;
        };
        let windows: Vec<(Entity, Option<u32>, Option<String>)> = self
            .toplevels
            .iter()
            .filter_map(|t| {
                let surface = t.wl_surface();
                let entity = self.entity_for_surface(&surface.id())?;
                let pid = surface
                    .client()
                    .and_then(|c| c.get_credentials(&self.display_handle).ok())
                    .and_then(|c| u32::try_from(c.pid).ok());
                let app_id = with_states(surface, |states| {
                    states.data_map.get::<XdgToplevelSurfaceData>().and_then(|d| d.lock().ok()?.app_id.clone())
                });
                Some((entity, pid, app_id))
            })
            .collect();
        let keys: Vec<(Option<u32>, Option<&str>)> = windows.iter().map(|(_, pid, id)| (*pid, id.as_deref())).collect();
        let pids = user.pid.map_or_else(Vec::new, |pid| lineage(std::path::Path::new("/proc"), pid));
        match pick_window(&keys, &pids, &user.app) {
            Some(index) => {
                let entity = windows[index].0;
                self.close_orb();
                self.activate_window(entity);
            }
            None => self.card_message(format!("{} has no window", row.app)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_is_found_by_pid_then_by_app_id() {
        let windows = [
            (Some(10), Some("foot")),
            (Some(20), Some("org.mozilla.firefox")),
            (None, Some("discord")),
            (None, Some("google-chrome")),
        ];
        assert_eq!(pick_window(&windows, &[20], "Anything"), Some(1), "pid first");
        assert_eq!(pick_window(&windows, &[77, 10], "Anything"), Some(0), "a child's parent owns the window");
        assert_eq!(pick_window(&windows, &[99], "Discord"), Some(2), "app_id, ignoring case");
        assert_eq!(pick_window(&windows, &[], "Firefox"), Some(1), "the app_id's last part");
        assert_eq!(pick_window(&windows, &[], "Google Chrome"), Some(3), "spaces and dashes don't count");
        assert_eq!(pick_window(&windows, &[99], "Zoom"), None);
    }

    #[test]
    fn the_lineage_walks_parents_on_a_fake_proc() {
        let root = std::env::temp_dir().join(format!("spatil-proc-lineage-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for (pid, ppid) in [(300, 200), (200, 100), (100, 1)] {
            std::fs::create_dir_all(root.join(pid.to_string())).unwrap();
            std::fs::write(root.join(pid.to_string()).join("stat"), format!("{pid} (my (odd) app) S {ppid} {pid} {pid} 0")).unwrap();
        }
        assert_eq!(lineage(&root, 300), vec![300, 200, 100]);
        assert_eq!(lineage(&root, 999), vec![999]);
        std::fs::remove_dir_all(&root).unwrap();
    }
}
