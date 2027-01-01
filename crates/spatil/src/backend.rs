pub mod drm;
pub mod scanout_fence;
#[cfg(feature = "fence-race")]
pub mod fence_race;
pub mod headless;
pub mod nested;
pub mod straight;
pub mod winit;

use std::sync::{Arc, OnceLock};

use calloop::signals::{Signal, Signals};
use smithay::reexports::calloop::EventLoop as CalloopEventLoop;
use smithay::reexports::calloop::generic::Generic;
use smithay::reexports::calloop::{Interest, Mode, PostAction};
use smithay::reexports::wayland_server::{Display, DisplayHandle};
use smithay::reexports::wayland_server::BindError;
use smithay::wayland::socket::ListeningSocketSource;
use spatil_config::SpatilConfig;

use crate::config_watcher::spawn_config_watcher;
use crate::ipc;
use crate::state::SpatilState;
use crate::state::client::ClientState;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Backend {
    /// In a window of another desktop.
    Winit,
    /// Shown nowhere, for tests.
    Headless,
    Drm,
}

impl Backend {
    fn named(name: &str) -> Option<Self> {
        match name {
            "winit" => Some(Self::Winit),
            "headless" => Some(Self::Headless),
            "drm" => Some(Self::Drm),
            _ => None,
        }
    }

    /// The computer is Spatil's to put to sleep, dim and speak for.
    fn real(self) -> bool {
        match self {
            Self::Drm => true,
            Self::Winit | Self::Headless => false,
        }
    }
}

/// Whether this is the user's own session: ask here before anything reaches past our clients.
pub fn real_session() -> bool {
    select().real()
}

/// What one output draws into.
pub enum OutputTarget {
    Nested(winit::NestedTarget),
    Drm(Box<drm::DrmTarget>),
    Headless(headless::HeadlessTarget),
    /// Frames rendered on request only (the design fixture), or none any more.
    OnRequest,
}

impl OutputTarget {
    pub fn drm(&self) -> Option<&drm::DrmTarget> {
        match self {
            Self::Drm(target) => Some(target),
            _ => None,
        }
    }

    pub fn drm_mut(&mut self) -> Option<&mut drm::DrmTarget> {
        match self {
            Self::Drm(target) => Some(target),
            _ => None,
        }
    }

    pub fn nested(&self) -> Option<&winit::NestedTarget> {
        match self {
            Self::Nested(target) => Some(target),
            _ => None,
        }
    }

    pub fn nested_mut(&mut self) -> Option<&mut winit::NestedTarget> {
        match self {
            Self::Nested(target) => Some(target),
            _ => None,
        }
    }
}

/// The device behind every output: nothing nested, the seat session and DRM device native.
pub enum BackendState {
    /// `away`: a test plays another desktop in front.
    Nested { away: bool, name: &'static str },
    Drm(Box<drm::DrmBackend>),
}

impl BackendState {
    pub fn nested() -> Self {
        Self::Nested { away: false, name: if select() == Backend::Headless { "headless" } else { "winit" } }
    }

    pub fn native(&self) -> bool {
        matches!(self, Self::Drm(_))
    }

    pub fn name(&self) -> &'static str {
        match self {
            Self::Nested { name, .. } => name,
            Self::Drm(_) => "drm",
        }
    }

    /// False while switched away to another VT: nothing of the session is on screen.
    pub fn active(&self) -> bool {
        match self {
            Self::Nested { away, .. } => !away,
            Self::Drm(drm) => drm.is_active(),
        }
    }

    pub fn drm(&self) -> Option<&drm::DrmBackend> {
        match self {
            Self::Drm(drm) => Some(drm),
            Self::Nested { .. } => None,
        }
    }

    pub fn drm_mut(&mut self) -> Option<&mut drm::DrmBackend> {
        match self {
            Self::Drm(drm) => Some(drm),
            Self::Nested { .. } => None,
        }
    }
}

impl SpatilState {
    /// After every turn of the event loop: apps get their answers whether or not anything is
    /// drawn. Never waits, and a client that can't be written to costs nobody else theirs.
    pub fn send_answers(&mut self) {
        if let Err(err) = self.display_handle.flush_clients() {
            tracing::warn!("failed to flush clients: {err}");
        }
    }
}

static CHOSEN: OnceLock<Backend> = OnceLock::new();

/// Decided once: `export_socket` sets the variable that `autodetect` reads.
pub fn select() -> Backend {
    *CHOSEN.get_or_init(|| match std::env::var("SPATIL_BACKEND").ok() {
        Some(name) => Backend::named(&name).unwrap_or_else(|| {
            tracing::warn!("unknown SPATIL_BACKEND={name:?}; auto-detecting");
            autodetect()
        }),
        None => autodetect(),
    })
}

/// For a run that draws pictures and starts no session, whatever started it.
pub fn choose_headless() {
    let _ = CHOSEN.set(Backend::Headless);
}

/// Headless: forgets the desktop it was started from, which Mesa's device picker would connect to.
/// Before any thread starts.
pub fn leave_the_desktop() {
    if select() == Backend::Headless {
        for name in ["WAYLAND_DISPLAY", "WAYLAND_SOCKET", "DISPLAY"] {
            unsafe { std::env::remove_var(name) };
        }
    }
}

fn autodetect() -> Backend {
    let in_session =
        std::env::var_os("WAYLAND_DISPLAY").is_some() || std::env::var_os("DISPLAY").is_some();
    if in_session {
        Backend::Winit
    } else {
        Backend::Drm
    }
}

pub fn run(config: SpatilConfig) {
    match select() {
        Backend::Winit => {
            tracing::info!("backend: winit (nested dev)");
            winit::run(config);
        }
        Backend::Headless => {
            tracing::info!("backend: headless (nothing is shown)");
            headless::run(config);
        }
        Backend::Drm => {
            tracing::info!("backend: drm (native)");
            drm::run(config);
        }
    }
}

/// The calloop loop plus the wayland/IPC/config-reload sources every backend needs;
/// the GPU and output are backend-specific and set up by the caller.
pub struct Harness {
    pub calloop: CalloopEventLoop<'static, SpatilState>,
    pub display_handle: DisplayHandle,
    /// Kept alive to hold the inotify watch open; dropping it stops hot-reload.
    pub config_watcher: Option<notify::RecommendedWatcher>,
    /// Our socket, which also names the IPC socket; exported as WAYLAND_DISPLAY by
    /// `export_socket` once the GPU adapter is chosen.
    pub socket_name: String,
}

/// Points this process (and every child it spawns) at our socket. Nested, this must wait until
/// the renderer exists: Mesa's device_select Vulkan layer connects to `$WAYLAND_DISPLAY` while
/// enumerating devices, and pointed at us it waits on a loop that is blocked waiting for it.
pub fn export_socket(socket_name: &str) {
    unsafe {
        std::env::set_var("WAYLAND_DISPLAY", socket_name);
    }
    crate::shell::launch::set_child_sockets(socket_name, socket_name);
}

/// The Wayland socket names to try, in order: the configured one, then `spatil-1`…`spatil-32`.
pub fn socket_candidates(configured: &str) -> Vec<String> {
    let mut out = vec![configured.to_string()];
    out.extend((1..=32).map(|n| format!("spatil-{n}")).filter(|n| n != configured));
    out
}

/// Binds the first free name. Another Spatil holds its name's lock file, so a second one
/// (nested, usually) moves on to the next.
fn bind_socket(configured: &str) -> Result<(ListeningSocketSource, String), String> {
    for name in socket_candidates(configured) {
        match ListeningSocketSource::with_name(&name) {
            Ok(socket) => {
                if name != configured {
                    tracing::warn!("Wayland socket {configured} is in use (another Spatil?); using {name}");
                }
                return Ok((socket, name));
            }
            Err(BindError::AlreadyInUse) => continue,
            Err(err) => return Err(format!("cannot create the Wayland socket {name}: {err}")),
        }
    }
    Err(format!("every Wayland socket name from {configured} to spatil-32 is in use"))
}

pub fn harness(config: &SpatilConfig) -> Result<Harness, String> {
    let calloop = CalloopEventLoop::<'static, SpatilState>::try_new().unwrap();

    let (config_tx, config_channel) =
        smithay::reexports::calloop::channel::channel::<SpatilConfig>();
    calloop
        .handle()
        .insert_source(config_channel, |event, _, state: &mut SpatilState| {
            if let smithay::reexports::calloop::channel::Event::Msg(new_config) = event {
                state.apply_config(new_config);
            }
        })
        .expect("failed to insert the config-reload event source");
    let config_watcher = spawn_config_watcher(config_tx);

    match Signals::new(&[Signal::SIGTERM, Signal::SIGINT]) {
        Ok(signals) => {
            let inserted = calloop.handle().insert_source(signals, |event, _, state: &mut SpatilState| {
                tracing::info!("{:?}: quitting", event.signal());
                state.should_quit = true;
            });
            if let Err(err) = inserted {
                tracing::warn!("cannot watch SIGTERM/SIGINT ({err}); they will end Spatil without cleaning up");
            }
        }
        Err(err) => tracing::warn!("cannot watch SIGTERM/SIGINT ({err}); they will end Spatil without cleaning up"),
    }

    let wayland_display = Display::<SpatilState>::new().unwrap();
    let display_handle = wayland_display.handle();

    let display_source = Generic::new(wayland_display, Interest::READ, Mode::Level);
    calloop
        .handle()
        .insert_source(display_source, |_, display, state: &mut SpatilState| {
            // SAFETY: this Generic source owns the Display for its entire life.
            unsafe { display.get_mut() }.dispatch_clients(state).unwrap();
            Ok(PostAction::Continue)
        })
        .expect("failed to init the wayland display event source");

    let (listening_socket, socket_name) = bind_socket(&config.general.socket_name)?;
    tracing::info!("Listening on WAYLAND_DISPLAY={socket_name}");
    if let Err(err) = ipc::init_ipc(&calloop.handle(), &socket_name) {
        tracing::warn!("failed to start IPC control socket: {err}; scripting disabled");
    }

    calloop
        .handle()
        .insert_source(listening_socket, |stream, _, state: &mut SpatilState| {
            if let Err(err) = state
                .display_handle
                .insert_client(stream, Arc::new(ClientState::default()))
            {
                tracing::warn!("Error adding wayland client: {err}");
            }
        })
        .expect("failed to init the wayland socket source");

    Ok(Harness {
        calloop,
        display_handle,
        config_watcher,
        socket_name,
    })
}

#[cfg(test)]
#[path = "tests/backend.rs"]
mod tests;
