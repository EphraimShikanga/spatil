//! The system's portal belongs to one session at a time: here it is made to belong to this one.

use smithay::reexports::calloop::channel::{Event, channel};

use crate::capture::sessions::{PORTAL, program_of};
use crate::state::SpatilState;
use crate::systemd::{self, PERSIST};

/// What the frontend and every backend are called, up to what they are for.
const FAMILY: &str = "xdg-desktop-portal";

/// A part of the portal that runs, and the session it was started for.
#[derive(Debug, Clone, PartialEq)]
struct Part {
    pid: u32,
    program: String,
    unit: String,
    display: Option<String>,
    desktop: Option<String>,
    persist: bool,
}

/// The session a part should be for.
#[derive(Debug, Clone, PartialEq)]
struct Ours {
    display: String,
    desktop: String,
    persist: bool,
}

impl Part {
    fn is_for(&self, ours: &Ours) -> bool {
        self.display.as_deref() == Some(&*ours.display)
            && self.desktop.as_deref() == Some(&*ours.desktop)
            && (self.program != PORTAL || self.persist == ours.persist)
    }
}

#[derive(Debug, PartialEq)]
enum Plan {
    Nothing,
    /// Stopped, they start again for this session as soon as an app asks.
    Stop(Vec<String>),
    /// One of them shows an app something now, and stopping it would end that.
    Wait,
}

/// `showing`: the processes that hand pictures of a screen to an app now.
fn plan(parts: &[Part], ours: &Ours, showing: &[u32]) -> Plan {
    let strange: Vec<&Part> = parts.iter().filter(|part| !part.is_for(ours)).collect();
    if strange.is_empty() {
        return Plan::Nothing;
    }
    if strange.iter().any(|part| showing.contains(&part.pid)) {
        return Plan::Wait;
    }
    Plan::Stop(strange.into_iter().map(|part| part.unit.clone()).collect())
}

/// The last `.service` a process is in, from its `/proc/PID/cgroup`.
fn unit_of(cgroup: &str) -> Option<String> {
    cgroup.trim().rsplit('/').find(|part| part.ends_with(".service")).map(str::to_string)
}

fn value_of(environ: &[u8], name: &str) -> Option<String> {
    let values = environ.split(|byte| *byte == 0).filter_map(|entry| std::str::from_utf8(entry).ok());
    values.filter_map(|entry| entry.split_once('=')).find(|(key, _)| *key == name).map(|(_, value)| value.to_string())
}

/// The parts that run as you. One that isn't a unit of yours is not ours to stop, so it isn't here.
fn running() -> Vec<Part> {
    let Ok(all) = std::fs::read_dir("/proc") else { return Vec::new() };
    let pids = all.flatten().filter_map(|entry| entry.file_name().to_str()?.parse::<u32>().ok());
    let part = |pid: u32| {
        let program = program_of(pid as i32).filter(|name| name.starts_with(FAMILY))?;
        // Only your own processes let you read this.
        let environ = std::fs::read(format!("/proc/{pid}/environ")).ok()?;
        Some(Part {
            pid,
            program,
            unit: unit_of(&std::fs::read_to_string(format!("/proc/{pid}/cgroup")).ok()?)?,
            display: value_of(&environ, "WAYLAND_DISPLAY"),
            desktop: value_of(&environ, "XDG_CURRENT_DESKTOP"),
            persist: value_of(&environ, PERSIST).is_some(),
        })
    };
    pids.filter_map(part).filter(|part| part.unit.starts_with(FAMILY)).collect()
}

/// At the end of the session: the next one must not find a portal that was started for this one.
pub(crate) fn let_go(display: &str) {
    let ours: Vec<String> = running().into_iter().filter(|part| part.display.as_deref() == Some(display)).map(|part| part.unit).collect();
    if !ours.is_empty() {
        systemd::stop_units(&ours);
    }
}

impl SpatilState {
    /// Looks at the running portal, and stops what was started for another session or with another
    /// setting. Called when the sound service has first reported, so that a call is known, when
    /// sharing ends, and when the setting changes. Only in a real session.
    pub(crate) fn claim_portal(&mut self) {
        if self.activation_env.is_none() {
            return;
        }
        let ours = Ours {
            display: std::env::var("WAYLAND_DISPLAY").unwrap_or_default(),
            desktop: "spatil".into(),
            persist: self.config.capture.share_again,
        };
        let (tx, rx) = channel::<Vec<Part>>();
        let (asked, was) = (ours.persist, self.portal_persists.replace(ours.persist));
        let seen = self.loop_handle.insert_source(rx, move |event, _, state: &mut SpatilState| {
            state.wake("who may share");
            if let Event::Msg(parts) = event {
                state.claim_parts(&parts, &ours);
            }
        });
        if let Err(err) = seen {
            return tracing::warn!("portal: {err}");
        }
        let look = move || {
            if was != Some(asked) {
                systemd::export(PERSIST, asked.then_some("permanent"));
            }
            let _ = tx.send(running());
        };
        if let Err(err) = std::thread::Builder::new().name("spatil-portal".into()).spawn(look) {
            tracing::warn!("portal: {err}");
        }
    }

    fn claim_parts(&mut self, parts: &[Part], ours: &Ours) {
        let showing = self.portal_viewed();
        match plan(parts, ours, &showing) {
            Plan::Nothing => {}
            Plan::Stop(units) => {
                tracing::info!("portal: {} started for another session or setting; stopping", units.join(", "));
                let stop = move || systemd::stop_units(&units);
                if let Err(err) = std::thread::Builder::new().name("spatil-portal".into()).spawn(stop) {
                    tracing::warn!("portal: {err}");
                }
            }
            Plan::Wait => {
                let theirs = parts.iter().any(|part| part.display.as_deref() != Some(&*ours.display));
                if theirs && !std::mem::replace(&mut self.portal_told, true) {
                    self.post_own_notice(
                        "Apps here can't share your screen yet",
                        "An app in your other session shares its screen now. Once that ends, sharing works here.",
                        None,
                    );
                }
            }
        }
    }
}

#[cfg(test)]
#[path = "tests/portal.rs"]
mod tests;
