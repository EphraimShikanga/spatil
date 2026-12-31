pub mod asked;
pub mod background;
pub mod client;
pub mod clipboard;
pub mod layers;
pub mod lock;
pub mod lock_phase;
pub mod popups;
pub mod subsurfaces;
pub mod held_buffers;
pub mod presentation;
pub mod presentation_time;
pub mod dialogs;
pub mod frame_callbacks;
pub mod giving;
pub mod glass;
pub mod landing;
pub mod opening;
pub mod panels;
pub mod picks;
pub mod places;
pub mod scenery;
pub mod stepping_back;
pub mod stranded;
pub mod docking;
pub mod drawer;
pub mod switching;
pub mod villages;
pub mod waiting;
pub mod window_back;

use std::collections::HashMap;
use std::time::Instant;

use std::time::Duration;

use cgmath::Vector3;
use spatil_config::{Action, KeyCombo, SceneMode, SessionState, SpatilConfig};
use spatil_shell::Shell;
use spatil_world::animation::{Easing, Physics};

use crate::input::drag::{Drag, Pull};
use crate::input::tile_line::LineDrag;
use crate::renderer::WgpuState;
use crate::shell::module::ModuleState;
use crate::shell::bluetooth::init_bluetooth;
use crate::shell::network::init_network;
use crate::shell::power::init_power;
use crate::shell::tray::{Tray, init_tray};
use crate::scene::animation::{self, OnComplete, Tween};
use crate::scene::components::{Popup, Spotlight, Transform, WaylandSurface};
use crate::scene::systems::update_map_visibility;
use smithay::backend::allocator::{Format, Fourcc};
use smithay::input::{Seat, SeatState};
use smithay::utils::{Logical, Point};
use smithay::reexports::calloop::{LoopHandle, LoopSignal};
use smithay::reexports::wayland_server::DisplayHandle;
use smithay::reexports::wayland_server::backend::ObjectId;
use smithay::desktop::PopupManager;
use smithay::wayland::compositor::CompositorState;
use smithay::wayland::dmabuf::{DmabufFeedbackBuilder, DmabufGlobal, DmabufState};
use smithay::wayland::output::OutputManagerState;
use smithay::wayland::selection::data_device::DataDeviceState;
use smithay::wayland::shell::wlr_layer::WlrLayerShellState;
use smithay::wayland::shell::xdg::{ToplevelSurface, XdgShellState};
use smithay::wayland::shm::ShmState;
use smithay::wayland::xdg_activation::XdgActivationState;

fn component_mul(a: Vector3<f32>, b: Vector3<f32>) -> Vector3<f32> {
    Vector3::new(a.x * b.x, a.y * b.y, a.z * b.z)
}

/// Guards a zero denominator, which a never-committed window's tween can hold.
fn component_ratio(target: Vector3<f32>, current: Vector3<f32>) -> Vector3<f32> {
    let ratio = |t: f32, c: f32| if c.abs() < 1e-6 { 1.0 } else { t / c };
    Vector3::new(
        ratio(target.x, current.x),
        ratio(target.y, current.y),
        1.0,
    )
}

const CENTRED_WINDOW_GRACE: Duration = Duration::from_secs(20);

#[derive(Debug)]
pub struct CentredWindows {
    pending: u32,
    until: Instant,
}

impl Default for CentredWindows {
    fn default() -> Self {
        Self { pending: 0, until: Instant::now() }
    }
}

impl CentredWindows {
    fn expect(&mut self, now: Instant, grace: Duration) {
        self.pending = self.pending.saturating_add(1);
        self.until = now + grace;
    }

    fn take(&mut self, now: Instant) -> bool {
        if self.pending == 0 {
            return false;
        }
        if now > self.until {
            self.pending = 0;
            return false;
        }
        self.pending -= 1;
        true
    }
}

fn env_flag(name: &str) -> bool {
    std::env::var(name).ok().is_some_and(|v| {
        matches!(
            v.as_str(),
            "1" | "true" | "TRUE" | "yes" | "YES" | "on" | "ON"
        )
    })
}

pub struct SpatilState {
    pub display_handle: DisplayHandle,
    pub loop_handle: LoopHandle<'static, SpatilState>,
    pub loop_signal: LoopSignal,
    pub wgpu_state: WgpuState,
    pub compositor_state: CompositorState,
    pub shm_state: ShmState,
    pub xdg_shell_state: XdgShellState,
    pub layer_shell_state: WlrLayerShellState,
    pub data_device_state: DataDeviceState,
    pub xdg_activation_state: XdgActivationState,
    pub xdg_decoration_state: smithay::wayland::shell::xdg::decoration::XdgDecorationState,
    pub xdg_dialog_state: smithay::wayland::shell::xdg::dialog::XdgDialogState,
    pub ime: crate::input::input_method::InputMethodStates,
    pub foreign_toplevel_list_state: smithay::wayland::foreign_toplevel_list::ForeignToplevelListState,
    pub foreign_toplevels: HashMap<ObjectId, smithay::wayland::foreign_toplevel_list::ForeignToplevelHandle>,
    pub xdg_foreign_state: smithay::wayland::xdg_foreign::XdgForeignState,
    pub viewporter_state: smithay::wayland::viewporter::ViewporterState,
    pub fractional_scale_state: smithay::wayland::fractional_scale::FractionalScaleManagerState,
    pub single_pixel_buffer_state: smithay::wayland::single_pixel_buffer::SinglePixelBufferState,
    pub presentation_state: smithay::wayland::presentation::PresentationState,
    pub primary_selection_state: smithay::wayland::selection::primary_selection::PrimarySelectionState,
    pub pointer_constraints_state: smithay::wayland::pointer_constraints::PointerConstraintsState,
    pub relative_pointer_state: smithay::wayland::relative_pointer::RelativePointerManagerState,
    pub pointer_gestures_state: smithay::wayland::pointer_gestures::PointerGesturesState,
    pub keyboard_shortcuts_inhibit_state: smithay::wayland::keyboard_shortcuts_inhibit::KeyboardShortcutsInhibitState,
    pub shortcuts_inhibitors: Vec<smithay::wayland::keyboard_shortcuts_inhibit::KeyboardShortcutsInhibitor>,
    /// The surface whose lock or confinement is active.
    pub pointer_constraint: Option<smithay::reexports::wayland_server::protocol::wl_surface::WlSurface>,
    /// A window let go with Super+Escape: no pointer constraint or shortcuts inhibitor until
    /// it is refocused.
    pub escaped: Option<smithay::reexports::wayland_server::backend::ObjectId>,
    /// Windows by when they last had keyboard focus, most recent first.
    pub mru: Vec<hecs::Entity>,
    pub switching: Option<switching::Switching>,
    /// What the pointer, a menu or the keyboard is doing to a workspace's name.
    pub names: crate::input::name_handle::NameHandle,
    pub kept_keys: crate::input::keyboard::KeptKeys,
    /// Which place every window has.
    pub villages: spatil_world::village::Villages<hecs::Entity>,
    /// What the places were last worked out for.
    pub laid_out: Option<spatil_world::layout::Layout>,
    pub standings: scenery::Standings,
    /// The output the window you last landed on was brought to.
    pub landed_on: Option<String>,
    /// The touchpad gesture in progress and where it was routed at begin.
    pub gesture: Option<crate::input::gestures::GestureSession>,
    pub touch: crate::input::touch::TouchRuntime,
    /// The focused windows on each output's glass, and what was there last.
    pub glasses: spatil_world::glass::Glasses<hecs::Entity>,
    /// The room their tiles had on the last frame, by output.
    pub glass_areas: Vec<(String, spatil_world::glass::Area)>,
    pub cursor_shape_state: smithay::wayland::cursor_shape::CursorShapeManagerState,
    pub session_lock_state: smithay::wayland::session_lock::SessionLockManagerState,
    pub idle_notifier_state: smithay::wayland::idle_notify::IdleNotifierState<SpatilState>,
    pub idle_inhibit_manager_state: smithay::wayland::idle_inhibit::IdleInhibitManagerState,
    pub security_context_state: smithay::wayland::security_context::SecurityContextState,
    pub output_power_state: crate::handlers::output_power::OutputPowerManagerState,
    pub output_management_state: crate::handlers::output_management::OutputManagementState,
    pub idle_holds: crate::shell::idle::IdleHolds,
    pub idle_policy: crate::shell::idle::IdlePolicy,
    pub wake_gate: crate::input::wake::WakeGate,
    pub session_lock: lock::SessionLock,
    pub night_light: crate::shell::night_light::NightLight,
    pub output_manager_state: OutputManagerState,
    pub dmabuf_state: DmabufState,
    pub dmabuf_global: Option<DmabufGlobal>,
    pub toplevels: Vec<ToplevelSurface>,
    pub popups: PopupManager,
    pub seat_state: SeatState<SpatilState>,
    pub seat: Seat<SpatilState>,
    pub pointer_location: Point<f64, Logical>,
    /// Every output, with its place, camera, backend target and per-output state.
    pub outputs: crate::outputs::Outputs,
    /// The device behind the outputs.
    pub backend: crate::backend::BackendState,
    pub start_time: std::time::Instant,
    pub world: hecs::World,
    pub config: SpatilConfig,
    pub keybindings: HashMap<KeyCombo, Action>,
    pub ipc_clients: Vec<crate::ipc::IpcClient>,
    pub ipc_next: u64,
    pub should_quit: bool,
    /// DRM: the systemd/D-Bus activation environment as found, put back on exit.
    pub activation_env: Option<crate::systemd::ActivationEnv>,
    /// The processes that handed a picture to somebody when the portal was last looked at.
    pub portal_seen: Option<Vec<u32>>,
    /// `[capture] share_again` as the portal was last told.
    pub portal_persists: Option<bool>,
    pub portal_told: bool,
    /// Autostart entries, hooks and the locker, ended on exit.
    pub children: crate::children::Children,
    pub x11: crate::x11::X11,
    pub last_frame: std::time::Instant,
    /// The last vblank that ticked the animations, from whichever output (DRM).
    pub vblank_clock: Option<Duration>,
    pub(crate) drag: Option<Drag>,
    pub(crate) pull: Option<Pull>,
    pub(crate) line_drag: Option<LineDrag>,
    pub travel: crate::input::travel::Travelling,
    pub window_backs: window_back::WindowBacks,
    pub resize: Option<crate::input::resize::Resize>,
    pub last_input: Instant,
    pub asking: asked::Asking,
    /// A new window in its place, about to come up.
    pub waiting: waiting::Waiting,
    pub hints: spatil_config::Hints,
    /// The orb, the control centre and the on-screen displays (shell/host.rs feeds it).
    pub shell: Shell,
    pub tray: Tray,
    pub pending_menu: Option<[f32; 4]>,
    pub network: Option<ModuleState>,
    pub battery: Option<ModuleState>,
    pub bluetooth: Option<ModuleState>,
    pub audio: Option<ModuleState>,
    pub bluetooth_status: Option<crate::shell::bluetooth::BluetoothStatus>,
    /// BlueZ's adapter and devices; None while absent (or not yet heard).
    pub bt: Option<spatil_services::bluez::BluezState>,
    pub bt_requests: Option<std::sync::mpsc::Sender<spatil_services::bluez::BtRequest>>,
    /// Polls the card while discovery runs, to stop it once the panel closes.
    pub bt_discovery: Option<smithay::reexports::calloop::RegistrationToken>,
    pub battery_status: Option<crate::shell::control::Battery>,
    /// UPower's charge and health, and power-profiles-daemon's modes, for the Power panel.
    pub power: crate::shell::power::PowerLive,
    pub power_requests: Option<std::sync::mpsc::Sender<spatil_services::power_profiles::PowerRequest>>,
    pub calendar: spatil_services::calendar_model::CalendarLive,
    /// logind's worker, dry-run record and Can* gates (shell/session.rs).
    pub logind: crate::shell::session::Logind,
    pub audio_status: Option<crate::shell::audio::AudioStatus>,
    /// The PipeWire graph's model; None until the worker reports, or while PipeWire is absent.
    pub sound: Option<spatil_services::pipewire::SoundState>,
    pub sound_requests: Option<std::sync::mpsc::Sender<spatil_services::pipewire::Request>>,
    /// Processes holding `/dev/video*` outside PipeWire, scanned while privacy is on.
    pub direct_camera: Vec<spatil_services::pipewire::V4l2User>,
    /// Volumes set here that PipeWire has not echoed yet (`audio::hold_local`).
    pub sound_local: crate::shell::audio::LocalVolumes,
    /// Capture nodes Stop muted, hidden until PipeWire's graph catches up.
    pub privacy_stopped: Vec<(u32, std::time::Instant)>,
    pub backlight: Option<crate::shell::services::Backlight>,
    /// External monitors' brightness over DDC/CI; none nested unless `[debug] nested_ddc`.
    pub ddc: Option<spatil_services::ddc::DdcMonitors>,
    pub net: spatil_services::nm::NetState,
    pub net_requests: Option<std::sync::mpsc::Sender<spatil_services::nm::NetRequest>>,
    /// Rescans every 15s while the Wi-Fi panel is open.
    pub wifi_scan: Option<smithay::reexports::calloop::RegistrationToken>,
    pub now_playing: Option<spatil_services::mpris::NowPlaying>,
    pub mpris_requests: Option<std::sync::mpsc::Sender<spatil_services::mpris::MprisRequest>>,
    /// Where the cover in the orb's art texture came from.
    pub art_url: Option<String>,
    /// The notification server's state and the Alerts model (shell/notify.rs).
    pub notify: crate::shell::notify::NotifyLive,
    pub cursor_hidden: bool,
    pub cursor: crate::cursor::CursorRuntime,
    pub commit_stats: crate::frame_stats::CommitStats,
    pub scanout_fences: crate::backend::scanout_fence::ScanoutFences,
    /// `[debug] scanout_fence` at startup: Spatil, not Smithay, releases apps' dmabufs.
    pub holds_buffers: bool,
    /// `SPATIL_FRAME_STATS`: each output's frame stats log a summary.
    pub frame_stats_log: bool,
    pub capture: crate::capture::Capture,
    /// libinput devices (DRM only), with what was applied to each.
    pub input_devices: Vec<crate::input::devices::KeptDevice>,
    /// Nested only: the real devices opened through a libinput path context.
    pub borrowed: Option<crate::input::borrow::Borrowed>,
    pub device_settings: crate::input::devices::DeviceSettings,
    pub lid_closed: bool,
    /// logind's lid-switch inhibitor is held (asked for; nested, only logged).
    pub lid_inhibitor: bool,
    /// The output the orb asked to live on, by name; the primary when absent.
    pub hud_output: Option<String>,
    pub drawer: drawer::DrawerHost,
    pub apps: crate::shell::apps::AppsRuntime,
    /// Whether the key held now is a tap on a modifier.
    pub tap: crate::input::tap::Tap,
    /// The output and size the HUD was last sized for.
    pub(crate) hud_host: (String, (u32, u32)),
    /// The effective xkb layout last seen, to notice a switch.
    pub keyboard_layout: Option<u32>,
    centred: CentredWindows,
    window_id_counter: u32,
}

impl SpatilState {
    pub fn new(
        display_handle: DisplayHandle,
        loop_handle: LoopHandle<'static, SpatilState>,
        loop_signal: LoopSignal,
        wgpu_state: WgpuState,
        config: SpatilConfig,
    ) -> Self {
        let start_time = std::time::Instant::now();
        let compositor_state = CompositorState::new_v6::<Self>(&display_handle);
        let shm_state = ShmState::new::<Self>(&display_handle, vec![]);
        let xdg_shell_state = XdgShellState::new::<Self>(&display_handle);
        let layer_shell_state = WlrLayerShellState::new_with_filter::<Self, _>(&display_handle, client::trusted);
        let data_device_state = DataDeviceState::new::<Self>(&display_handle);
        let mut seat_state = SeatState::new();
        let mut seat = seat_state.new_wl_seat(&display_handle, "seat0");
        crate::input::xkb::add_keyboard(&mut seat, &config.keyboard);
        seat.add_pointer();
        seat.add_touch_with_default_grab(crate::input::touch::default_touch_grab);
        let output_manager_state = OutputManagerState::new_with_xdg_output::<Self>(&display_handle);
        let xdg_activation_state = XdgActivationState::new::<Self>(&display_handle);
        let ime = crate::input::input_method::InputMethodStates::new(&display_handle);
        let foreign_toplevel_list_state =
            smithay::wayland::foreign_toplevel_list::ForeignToplevelListState::new_with_filter::<Self>(&display_handle, client::trusted);
        let xdg_dialog_state = smithay::wayland::shell::xdg::dialog::XdgDialogState::new::<Self>(&display_handle);
        let xdg_foreign_state = smithay::wayland::xdg_foreign::XdgForeignState::new::<Self>(&display_handle);
        let xdg_decoration_state =
            smithay::wayland::shell::xdg::decoration::XdgDecorationState::new::<Self>(&display_handle);
        let viewporter_state = smithay::wayland::viewporter::ViewporterState::new::<Self>(&display_handle);
        let fractional_scale_state =
            smithay::wayland::fractional_scale::FractionalScaleManagerState::new::<Self>(&display_handle);
        let single_pixel_buffer_state =
            smithay::wayland::single_pixel_buffer::SinglePixelBufferState::new::<Self>(&display_handle);
        let primary_selection_state =
            smithay::wayland::selection::primary_selection::PrimarySelectionState::new::<Self>(&display_handle);
        let presentation_state = smithay::wayland::presentation::PresentationState::new::<Self>(
            &display_handle,
            libc::CLOCK_MONOTONIC as u32,
        );
        let pointer_constraints_state =
            smithay::wayland::pointer_constraints::PointerConstraintsState::new::<Self>(&display_handle);
        let relative_pointer_state =
            smithay::wayland::relative_pointer::RelativePointerManagerState::new::<Self>(&display_handle);
        let pointer_gestures_state =
            smithay::wayland::pointer_gestures::PointerGesturesState::new::<Self>(&display_handle);
        let keyboard_shortcuts_inhibit_state =
            smithay::wayland::keyboard_shortcuts_inhibit::KeyboardShortcutsInhibitState::new::<Self>(&display_handle);
        let cursor_shape_state = smithay::wayland::cursor_shape::CursorShapeManagerState::new::<Self>(&display_handle);
        let session_lock_state =
            smithay::wayland::session_lock::SessionLockManagerState::new::<Self, _>(&display_handle, client::trusted);
        let idle_notifier_state =
            smithay::wayland::idle_notify::IdleNotifierState::new(&display_handle, loop_handle.clone());
        let idle_inhibit_manager_state =
            smithay::wayland::idle_inhibit::IdleInhibitManagerState::new::<Self>(&display_handle);
        crate::handlers::image_copy_capture::create_globals(&display_handle);
        crate::handlers::screencopy::create_global(&display_handle);
        let security_context_state =
            smithay::wayland::security_context::SecurityContextState::new::<Self, _>(&display_handle, client::trusted);
        let output_power_state = crate::handlers::output_power::OutputPowerManagerState::new(&display_handle);
        let output_management_state = crate::handlers::output_management::OutputManagementState::new(&display_handle);

        // Only advertise zwp_linux_dmabuf_v1 if the device can actually import
        // dmabufs; advertising formats we can't back would break clients.
        // Linear-only: we have no way (yet) to query which vendor tiled
        // modifiers the GPU supports through wgpu-hal, so we don't claim them.
        let mut dmabuf_state = DmabufState::new();
        let dmabuf_disabled = env_flag("SPATIL_DISABLE_DMABUF");
        let dmabuf_global = if dmabuf_disabled {
            tracing::warn!(
                "SPATIL_DISABLE_DMABUF is set; not advertising zwp_linux_dmabuf_v1 (forcing SHM-only clients)"
            );
            None
        } else if wgpu_state
            .device
            .features()
            .contains(wgpu::Features::VULKAN_EXTERNAL_MEMORY_DMA_BUF)
        {
            let modifiers = &wgpu_state.dmabuf_modifiers;
            let mut formats = Vec::new();
            for &modifier in modifiers {
                formats.push(Format {
                    code: Fourcc::Argb8888,
                    modifier,
                });
                formats.push(Format {
                    code: Fourcc::Xrgb8888,
                    modifier,
                });
            }
            // Prefer the v4+ feedback global: Mesa's EGL platform learns which
            // GPU to allocate on from feedback's `main_device` (there is no
            // legacy wl_drm in Smithay). With a bare v3 global, Mesa can't
            // identify the device ("failed to get driver name for fd -1") and
            // hardware EGL contexts fail entirely -- verified empirically.
            let global = match wgpu_state.main_device_id {
                Some(main_device) => match DmabufFeedbackBuilder::new(main_device, formats.clone()).build()
                {
                    Ok(feedback) => {
                        tracing::info!(
                            modifiers = ?wgpu_state.dmabuf_modifiers,
                            "advertising zwp_linux_dmabuf_v1 v4 with feedback \
                             (main_device set; Argb8888/Xrgb8888)"
                        );
                        dmabuf_state
                            .create_global_with_default_feedback::<Self>(&display_handle, &feedback)
                    }
                    Err(err) => {
                        tracing::warn!(
                            "failed to build dmabuf feedback ({err}); falling back to v3 global"
                        );
                        dmabuf_state.create_global::<Self>(&display_handle, formats)
                    }
                },
                None => {
                    tracing::info!(
                        "advertising zwp_linux_dmabuf_v1 v3 (no main_device available; \
                         hardware clients may fall back to software rendering)"
                    );
                    dmabuf_state.create_global::<Self>(&display_handle, formats)
                }
            };
            Some(global)
        } else {
            tracing::warn!("wgpu device lacks VULKAN_EXTERNAL_MEMORY_DMA_BUF; running SHM-only");
            None
        };

        let keybindings = config.compile_keybindings();
        let shell = Shell::new(&config);
        let holds_buffers = config.debug.scanout_fence;
        let cursor = crate::cursor::CursorRuntime::new(crate::cursor::CursorSettings::from_config(&config.cursor));
        crate::shell::launch::set_child_overrides(&config.session.child_env);

        let mut state = Self {
            display_handle,
            loop_handle,
            loop_signal,
            wgpu_state,
            compositor_state,
            shm_state,
            xdg_shell_state,
            layer_shell_state,
            data_device_state,
            xdg_activation_state,
            xdg_decoration_state,
            xdg_dialog_state,
            ime,
            foreign_toplevel_list_state,
            foreign_toplevels: HashMap::new(),
            xdg_foreign_state,
            viewporter_state,
            fractional_scale_state,
            single_pixel_buffer_state,
            presentation_state,
            primary_selection_state,
            pointer_constraints_state,
            relative_pointer_state,
            pointer_gestures_state,
            keyboard_shortcuts_inhibit_state,
            shortcuts_inhibitors: Vec::new(),
            pointer_constraint: None,
            escaped: None,
            mru: Vec::new(),
            switching: None,
            names: Default::default(),
            kept_keys: Default::default(),
            villages: Default::default(),
            laid_out: None,
            standings: scenery::Standings::default(),
            landed_on: None,
            gesture: None,
            touch: Default::default(),
            glasses: Default::default(),
            glass_areas: Vec::new(),
            cursor_shape_state,
            session_lock_state,
            idle_notifier_state,
            idle_inhibit_manager_state,
            security_context_state,
            output_power_state,
            output_management_state,
            idle_holds: Default::default(),
            idle_policy: Default::default(),
            wake_gate: Default::default(),
            session_lock: Default::default(),
            night_light: crate::shell::night_light::NightLight::new(
                crate::shell::services::live_services() && config.night_light.enabled,
                config.night_light.temperature,
            ),
            output_manager_state,
            dmabuf_state,
            dmabuf_global,
            toplevels: Vec::new(),
            popups: PopupManager::default(),
            seat_state,
            seat,
            pointer_location: (0.0, 0.0).into(),
            outputs: Default::default(),
            backend: crate::backend::BackendState::nested(),
            start_time,
            world: hecs::World::new(),
            config,
            keybindings,
            ipc_clients: Vec::new(),
            ipc_next: 0,
            should_quit: false,
            activation_env: None,
            portal_seen: None,
            portal_persists: None,
            portal_told: false,
            children: Default::default(),
            x11: Default::default(),
            last_frame: std::time::Instant::now(),
            vblank_clock: None,
            drag: None,
            pull: None,
            line_drag: None,
            travel: Default::default(),
            window_backs: Default::default(),
            resize: None,
            last_input: Instant::now(),
            asking: Default::default(),
            waiting: Default::default(),
            hints: Default::default(),
            shell,
            tray: Tray::default(),
            pending_menu: None,
            network: None,
            battery: None,
            bluetooth: None,
            audio: None,
            bluetooth_status: None,
            bt: None,
            bt_requests: None,
            bt_discovery: None,
            battery_status: None,
            power: Default::default(),
            power_requests: None,
            calendar: Default::default(),
            logind: crate::shell::session::Logind {
                dry_run: spatil_services::logind::DryRunLog::new(crate::shell::session::dry_run_now()),
                ..Default::default()
            },
            audio_status: None,
            sound: None,
            sound_requests: None,
            direct_camera: Vec::new(),
            sound_local: Default::default(),
            privacy_stopped: Vec::new(),
            backlight: crate::shell::services::Backlight::probe(),
            ddc: None,
            net: Default::default(),
            net_requests: None,
            wifi_scan: None,
            now_playing: None,
            mpris_requests: None,
            art_url: None,
            notify: Default::default(),
            cursor_hidden: false,
            cursor,
            commit_stats: Default::default(),
            scanout_fences: Default::default(),
            holds_buffers,
            frame_stats_log: env_flag("SPATIL_FRAME_STATS"),
            capture: crate::capture::Capture::default(),
            input_devices: Vec::new(),
            borrowed: None,
            device_settings: Default::default(),
            lid_closed: false,
            lid_inhibitor: false,
            hud_output: None,
            drawer: Default::default(),
            apps: Default::default(),
            tap: Default::default(),
            hud_host: (String::new(), (0, 0)),
            keyboard_layout: None,
            centred: CentredWindows::default(),
            window_id_counter: 1,
        };
        let remembered = SessionState::load();
        state.restore_shell(&remembered);
        state.hints = remembered.hints;
        let input = state.config.input.clone();
        state.load_device_settings(&input, true);
        state.load_gesture_config(&input.gestures, true);
        if let Some(error) = input.travel_mode().1 {
            tracing::warn!("{error}");
        }
        for error in state.config.workspaces.checked().1.into_iter().chain(state.config.recording.checked().1) {
            tracing::warn!("{error}");
        }
        let config = state.config.clone();
        state.load_power_key(&config, true);
        state.load_lid_close(&config, true);
        state.load_lid_actions(&config.session, true);
        state.init_keyboard();
        state.shell.card.night_light = state.night_light.enabled;
        if crate::shell::services::live_services() {
            let tray_requests = init_tray(&state.loop_handle);
            state.tray.attach(tray_requests);
            init_network(&state.loop_handle);
            state.power_requests = init_power(&state.loop_handle);
            state.calendar = crate::shell::calendar::init_calendar(&state.loop_handle);
            crate::shell::session::init_logind(&mut state);
            crate::shell::idle::init_idle_policy(&mut state);
            state.bt_requests = init_bluetooth(&state.loop_handle);
            state.sound_requests = crate::shell::audio::init_sound(&state.loop_handle);
            state.net_requests = crate::shell::nm::init_nm(&state.loop_handle);
            crate::shell::notify::init_notifications(&mut state);
            let loop_handle = state.loop_handle.clone();
            if let Some(backlight) = state.backlight.as_mut() {
                crate::shell::backlight::init_backlight(&loop_handle, backlight);
            }
            state.mpris_requests = crate::shell::mpris::init_mpris(&state.loop_handle);
            state.ddc = crate::shell::ddc::init_ddc(&state);
        }
        state
    }

    /// Resolves the pending `wl_surface.frame()` callbacks of what `index` shows, so clients
    /// draw their next frame. Called by both backends after an output presents a frame;
    /// without it real clients freeze after their first.
    pub fn reveal_pending(&mut self) {
        let timeout = Duration::from_millis(self.config.windows.map_timeout_ms);
        // One that only waits for an answer places no windows.
        let has_ipc = self.ipc_clients.iter().any(|client| !client.asks);
        let revealed = update_map_visibility(&mut self.world, has_ipc, timeout);
        for &entity in &revealed {
            self.land_opened(entity);
        }
        if revealed.is_empty() || !self.config.animation.enabled {
            return;
        }
        let mode = self.config.scene_graph.scene_mode();
        let open_ms = self.config.animation.open_ms;
        for entity in revealed {
            if self.is_dialog(entity) {
                crate::scene::tether::rise_start(&mut self.world, entity);
                continue;
            }
            // It grows into its tile, if it came to you.
            if self.is_opening(entity) {
                continue;
            }
            let Some(resting) = animation::resting_pose(&self.world, entity) else { continue };
            let start = match self.config.reduced_motion() {
                true => resting.unseen(),
                false => animation::open_start(mode, &resting),
            };
            if let Ok(transform) = self.world.query_one_mut::<&mut Transform>(entity) {
                start.apply_to(transform);
            }
            animation::tween_entity(
                &mut self.world,
                entity,
                start,
                resting,
                open_ms,
                Easing::EaseOutCubic,
                OnComplete::Remove,
            );
        }
    }

    fn raise_pending_spotlights(&mut self) {
        let ready: Vec<hecs::Entity> = self
            .world
            .query::<(&Spotlight, &WaylandSurface)>()
            .iter()
            .filter(|(_, (_, surface))| surface.visible && surface.size.1 > 0)
            .map(|(entity, _)| entity)
            .collect();
        for entity in ready {
            let _ = self.world.remove_one::<Spotlight>(entity);
            self.spotlight(entity);
        }
    }

    pub fn tick_animations(&mut self, dt_ms: f32) {
        self.popups.cleanup();
        self.raise_pending_spotlights();
        self.update_hud_layout();
        let dt_ms = dt_ms.min(50.0);
        for id in animation::update(&mut self.world, dt_ms) {
            self.wgpu_state.remove_texture(&id);
        }
        let physics = self.physics();
        animation::integrate(&mut self.world, dt_ms, physics);
        self.tick_opening(dt_ms);
        self.tick_dialogs(dt_ms);
        self.tick_switching(dt_ms);
        self.tick_choosing();
        self.tick_recording();
        self.tick_watchers();
        self.tick_waiting();
        self.tick_giving(dt_ms);
        self.tick_names_held(dt_ms);
        self.follow_layout();
        self.tick_carrying(dt_ms);
        let family = self.standing_family();
        let pace = self.travel_pace();
        let was_moving = self.wgpu_state.body.moving();
        self.wgpu_state.body.tick(dt_ms / 1000.0, pace, family);
        self.hold_window();
        let arrived = was_moving && !self.wgpu_state.body.moving();
        if arrived && self.drag.is_none() && !self.travel.going() && !self.cursor.touched && !self.screen_off() {
            self.point_again();
        }
        self.tick_output_views(dt_ms);
        self.carry_raised();
        self.carry_leaving();
        self.carry_panels(dt_ms);
        self.wgpu_state.scene_transition.tick(dt_ms);
        self.tick_lens_ease(dt_ms);
        self.tick_backdrop(dt_ms);
        self.tick_glass();
        self.tick_session_lock();
        self.tick_night_light(dt_ms);
        self.tick_idle_holds();
        self.tick_idle_dim(dt_ms);
        self.tick_shell(dt_ms);
        self.flush_resize();
        self.flush_line();
        // Focus changes and moving windows both start or end constraints; never from inside
        // focus_changed, which may run under the pointer's lock.
        self.refresh_pointer_constraint();
        self.refresh_shortcuts_inhibitors();
        self.sync_input_method();
        self.tell_modifiers();
        self.update_cursor();
        self.shell.publish_hud_text(&mut self.wgpu_state.hud);
        self.draw_choosing();
        self.wgpu_state.pose_world(&mut self.world);
        self.derive_output_cameras();
        self.tick_picked_icon(dt_ms);
        self.tick_window_backs();
        self.tick_scenery(dt_ms);
    }

    fn physics(&self) -> Physics {
        Physics {
            damping: self.config.animation.damping,
            spring_stiffness: self.config.animation.spring_stiffness,
            spring_damping: self.config.animation.spring_damping,
        }
    }

    /// The primary output's frames, with every commit.
    pub fn frame_stats_report(&self) -> serde_json::Value {
        let backend = self.backend.name();
        let dmabuf = self.dmabuf_global.is_some();
        let Some(primary) = self.outputs.primary() else {
            return crate::frame_stats::FrameStats::new(false).report(backend, dmabuf, &self.commit_stats);
        };
        primary.frame_stats.report(backend, dmabuf, &self.commit_stats)
    }

    pub fn reset_frame_stats(&mut self) {
        self.commit_stats.reset();
        for slot in self.outputs.iter_mut() {
            slot.frame_stats.reset();
        }
    }

    /// CPU-clock frame delta (winit backend). DRM uses the vblank timestamp instead.
    pub fn cpu_dt_ms(&mut self) -> f32 {
        let now = std::time::Instant::now();
        let dt = (now - self.last_frame).as_secs_f32() * 1000.0;
        self.last_frame = now;
        dt
    }

    pub fn expect_centred_window(&mut self) {
        self.centred.expect(Instant::now(), CENTRED_WINDOW_GRACE);
    }

    pub fn take_centred_window(&mut self) -> bool {
        self.centred.take(Instant::now())
    }

    pub fn next_window_id(&mut self) -> u32 {
        let id = self.window_id_counter;
        self.window_id_counter = self.window_id_counter.wrapping_add(1);
        id
    }

    /// Once the socket listens and the renderer exists: on DRM, export the session to systemd
    /// and D-Bus and tell systemd it is ready; then autostart. Nested touches neither manager.
    pub fn begin_session(&mut self) {
        self.open_x11_door();
        if self.backend.native() {
            self.activation_env = Some(crate::systemd::ActivationEnv::import());
            crate::systemd::notify_ready();
        } else {
            tracing::info!("nested: not touching the systemd/D-Bus activation environment");
        }
        self.run_autostart();
    }

    /// The clean exit, from `quit`, logout, SIGTERM or SIGINT.
    pub fn shutdown(&mut self) {
        if let Some(env) = self.activation_env.take() {
            env.restore();
            crate::portal::let_go(&std::env::var("WAYLAND_DISPLAY").unwrap_or_default());
        }
        self.children.terminate(crate::children::GRACE);
        self.x11 = Default::default();
    }

    pub fn run_autostart(&mut self) {
        let config_dir = SpatilConfig::config_dir();
        for entry in self.config.autostart.exec.clone() {
            let mut cmd = crate::shell::launch::shell_command(&entry);
            crate::children::own_group(&mut cmd);
            if let Some(dir) = &config_dir {
                cmd.current_dir(dir);
            }
            match crate::shell::launch::start(&mut cmd) {
                Ok(child) => {
                    tracing::info!("autostart: launched {entry:?}");
                    self.children.track(&child, &entry);
                }
                Err(err) => tracing::warn!("autostart: failed to launch {entry:?}: {err}"),
            }
        }
    }

    pub fn entity_for_surface(&self, surface_id: &ObjectId) -> Option<hecs::Entity> {
        self.world
            .query::<&WaylandSurface>()
            .iter()
            .find(|(_, s)| &s.id == surface_id && !s.closing)
            .map(|(entity, _)| entity)
    }

    pub fn mark_committed(&mut self, surface_id: &ObjectId) -> Option<u32> {
        for (_entity, surface) in self.world.query_mut::<&mut WaylandSurface>() {
            if &surface.id == surface_id && surface.committed_at.is_none() {
                surface.committed_at = Some(Instant::now());
                return Some(surface.window_id);
            }
        }
        None
    }

    /// Scale follows the committed buffer, never the config; an in-flight tween has
    /// its endpoints rescaled rather than clobbering it
    pub fn set_window_size(&mut self, surface_id: &ObjectId, width: u32, height: u32) {
        let Some(entity) = self.entity_for_surface(surface_id) else {
            return;
        };
        let scale = self.drawn_size(entity, (width, height));
        let mut sized = None;
        for (entity, (transform, surface, popup, tween)) in self.world.query_mut::<(
            &mut Transform,
            &mut WaylandSurface,
            Option<&Popup>,
            Option<&mut Tween>,
        )>() {
            if &surface.id != surface_id {
                continue;
            }
            surface.size = (width, height);
            if popup.is_some() {
                return;
            }
            if let Some(tween) = tween {
                let ratio = component_ratio(scale, tween.end.scale);
                tween.start.scale = component_mul(tween.start.scale, ratio);
                tween.end.scale = component_mul(tween.end.scale, ratio);
            }
            transform.scale.x = scale.x;
            transform.scale.y = scale.y;
            sized = Some((entity, surface.visible));
            break;
        }
        match sized {
            Some((entity, true)) => {
                self.keep_at_home(entity);
                self.land_opened(entity);
            }
            Some((entity, false)) => {
                self.place_opening(entity);
                self.keep_at_home(entity);
            }
            None => {}
        }
    }

    pub fn toggle_scene(&mut self) {
        let next = match self.config.scene_graph.scene_mode() {
            SceneMode::Strata => SceneMode::Aether,
            SceneMode::Aether => SceneMode::Strata,
        };
        self.set_scene(next);
    }

    pub fn set_scene(&mut self, mode: SceneMode) {
        if self.config.scene_graph.scene_mode() == mode {
            return;
        }
        let mut config = self.config.clone();
        config.scene_graph.mode = mode.as_str().to_string();
        tracing::info!("switching scene to {}", mode.as_str());
        self.apply_config(config);
    }

    pub fn apply_config(&mut self, config: SpatilConfig) {
        self.keybindings = config.compile_keybindings();
        if config.shell.orb_corner != self.config.shell.orb_corner {
            self.forget_orb_corner();
        }

        let old_keyboard = self.config.keyboard.clone();
        self.reload_keyboard(&old_keyboard, &config.keyboard);

        self.load_device_settings(&config.input, false);
        self.load_gesture_config(&config.input.gestures, false);
        self.load_power_key(&config, false);
        self.reload_borrowed_devices(&config);
        self.load_lid_close(&config, false);
        self.load_lid_actions(&config.session, false);
        self.reload_cursor_theme(&config.cursor);
        crate::shell::launch::set_child_overrides(&config.session.child_env);

        let old_mode = self.wgpu_state.scene_mode;
        self.wgpu_state
            .apply_scene_config(
                &config.scene_graph,
                &config.input,
                &config.shell,
            );
        self.shell.configure(&config);
        let flight = config.animation.travel_ms / 1000.0;
        self.wgpu_state.body.set_flight(flight);
        self.outputs.iter_mut().for_each(|slot| slot.view.set_flight(flight));
        let new_mode = config.scene_graph.scene_mode();
        if old_mode != new_mode && config.animation.enabled {
            self.wgpu_state
                .scene_transition
                .start(old_mode, new_mode, config.animation.switch_ms);
        }
        if config.input.travel != self.config.input.travel
            && let Some(error) = config.input.travel_mode().1
        {
            tracing::warn!("{error}");
        }

        if config.workspaces != self.config.workspaces {
            for error in config.workspaces.checked().1 {
                tracing::warn!("{error}");
            }
        }

        if config.recording != self.config.recording {
            for error in config.recording.checked().1 {
                tracing::warn!("{error}");
            }
        }

        let night_light = self.config.night_light.clone();
        self.apply_night_light_config(&night_light, &config.night_light);
        self.notify_config_changed(&config);
        let old = std::mem::replace(&mut self.config, config);
        let old_outputs = old.outputs;
        if old.output != self.config.output {
            self.apply_output_config();
        }
        if old.search.remember_days != self.config.search.remember_days {
            self.weigh_apps();
        }
        if old_outputs.model != self.config.outputs.model {
            if let Some(error) = self.config.outputs.model_mode().1 {
                tracing::warn!("{error}");
            }
            self.output_model_changed(old_outputs.model_mode().0);
        }
        if old_outputs.primary != self.config.outputs.primary {
            self.reorder_outputs();
        }
        if old.x11 != self.config.x11 {
            self.x11_config_changed(old.x11);
        }
        if old.capture.share_again != self.config.capture.share_again {
            self.claim_portal();
        }
        self.sync_privacy();
        self.sync_lid_inhibitor();
        tracing::info!("configuration reloaded");
    }
}

#[cfg(test)]
#[path = "tests/state.rs"]
mod centred_tests;
