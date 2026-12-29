//! Whether you asked for a window, or it opened by itself.

use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};

use hecs::Entity;
use smithay::reexports::wayland_server::Resource;
use smithay::wayland::xdg_activation::XdgActivationTokenData;

use crate::familiar::launch;
use crate::familiar::privacy::lineage;
use crate::scene::components::{Asked, WaylandSurface};
use crate::state::SpatilState;

/// How long a program you started may take to show its window.
pub const LAUNCH_LIFETIME: Duration = Duration::from_secs(30);
/// How long after a key or a click a window can still be the answer to it.
pub const PRESS_LIFETIME: Duration = Duration::from_secs(10);

/// On a token: Spatil made it for a program you started, perhaps by picking an app.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Launched {
    pub pick: Option<u32>,
}
/// On a token: the app you were using made it, just after a key or a click.
pub(crate) struct FromYou;

/// What you started and when you last pressed something.
#[derive(Debug, Default)]
pub struct Asking {
    started: Vec<(u32, Instant)>,
    pressed: Option<Instant>,
}

impl Asking {
    pub fn note_press(&mut self, now: Instant) {
        self.pressed = Some(now);
    }

    fn note_start(&mut self, pid: u32, now: Instant) {
        self.started.retain(|(_, at)| now - *at < LAUNCH_LIFETIME);
        self.started.push((pid, now));
    }

    fn just_pressed(&self, now: Instant) -> bool {
        self.pressed.is_some_and(|at| now - at < PRESS_LIFETIME)
    }

    /// Whether a window of `family` (its process, then its parents) answers something you did in
    /// `using`. A start is answered once.
    fn answers(&mut self, family: &[u32], using: Option<u32>, now: Instant) -> bool {
        let fresh = |(pid, at): &(u32, Instant)| family.contains(pid) && now - *at < LAUNCH_LIFETIME;
        if let Some(i) = self.started.iter().position(fresh) {
            self.started.remove(i);
            return true;
        }
        self.just_pressed(now) && using.is_some_and(|pid| family.contains(&pid))
    }
}

impl SpatilState {
    /// Starts a program for you: it carries a token, so its window can say you asked for it.
    pub(crate) fn launch(&mut self, command: &str) {
        let cmd = crate::familiar::launch::shell_command(command);
        if let Err(err) = self.start(cmd, None) {
            tracing::warn!("failed to exec {command:?}: {err}");
        }
    }

    /// The same, for a command that is ready. `pick` is told by its windows' token.
    pub(crate) fn start(&mut self, mut cmd: Command, pick: Option<u32>) -> std::io::Result<u32> {
        self.xdg_activation_state.retain_tokens(|_, data| data.timestamp.elapsed() < LAUNCH_LIFETIME);
        let data = XdgActivationTokenData::default();
        data.user_data.insert_if_missing_threadsafe(|| Launched { pick });
        let token = self.xdg_activation_state.create_external_token(data).0.to_string();
        let pid = launch::start(cmd.env("XDG_ACTIVATION_TOKEN", &token).env("DESKTOP_STARTUP_ID", &token))?.id();
        self.asking.note_start(pid, Instant::now());
        Ok(pid)
    }

    /// Whether a client's token comes from something you just did in the window you're using.
    pub(crate) fn token_is_from_you(&self, data: &XdgActivationTokenData) -> bool {
        let using = self.seat.get_keyboard().and_then(|k| k.current_focus()).and_then(|s| s.client()).map(|c| c.id());
        data.client_id.is_some() && data.client_id == using && self.asking.just_pressed(Instant::now())
    }

    fn pid_of(&self, entity: Entity) -> Option<u32> {
        let client = self.world.get::<&WaylandSurface>(entity).ok()?.surface.client()?;
        u32::try_from(client.get_credentials(&self.display_handle).ok()?.pid).ok()
    }

    /// The process of `entity`'s app, then its parents.
    pub(crate) fn family_of(&self, entity: Entity) -> Vec<u32> {
        self.pid_of(entity).map(|pid| lineage(Path::new("/proc"), pid)).unwrap_or_default()
    }

    /// Whether you asked for `entity`, perhaps from the window `using`.
    pub(crate) fn asked_for(&mut self, entity: Entity, using: Entity) -> bool {
        if let Some(comes_up) = self.picked_comes_up(entity) {
            return comes_up;
        }
        if self.world.satisfies::<&Asked>(entity).unwrap_or(false) {
            return true;
        }
        let Some(pid) = self.pid_of(entity) else {
            return false;
        };
        let using = self.pid_of(using);
        self.asking.answers(&lineage(Path::new("/proc"), pid), using, Instant::now())
    }
}

#[cfg(test)]
#[path = "../tests/state/asked.rs"]
mod tests;
