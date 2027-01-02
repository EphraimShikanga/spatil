//! The shell's host: the system's facts and data go in, its requests come out.

use std::collections::HashSet;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use smithay::desktop::layer_map_for_output;
use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use smithay::utils::{Logical, Point, Rectangle};
use spatil_config::{Corner, SceneMode, SessionState};
use spatil_shell::system::{self, AlertRequest, BtRow, MediaRequest, Request, Sources, WifiRequest};
use spatil_shell::tuck::Reach;
use spatil_shell::{Shell, geom};
use spatil_hud::widgets;
use spatil_services::bluez::{BtRequest, Group};
use spatil_services::logind::LogindRequest;
use spatil_services::mpris::{MprisRequest, Playback};
use spatil_services::nm::NetRequest;
use spatil_services::notify_model::Stamp;
use spatil_services::pipewire::{Mute, Request as SoundRequest};
use spatil_services::power_profiles::{self, PowerRequest, Profile, Profiles};
use spatil_services::sanitize::sanitize;
use spatil_services::{calendar_model, nm};

use crate::capture::choosing::{Purpose, Wanted};
use crate::cursor::FlightCursor;
use crate::shell::card::{Panel, Slider};
use crate::shell::control::WifiNetwork;
use crate::shell::level::LevelKind;
use crate::shell::module::{ModuleId, ModuleState};
use crate::shell::sample::{BtState, Source};
use crate::redraw::Next;
use crate::state::SpatilState;
use crate::state::glass::GAP;

fn source(present: bool) -> Source {
    if present { Source::Live } else { Source::Absent }
}

const SCAN_EVERY: Duration = Duration::from_secs(15);
const DISCOVERY_CHECK: Duration = Duration::from_millis(500);

pub fn at(point: Point<f64, Logical>) -> geom::Point {
    geom::Point { x: point.x, y: point.y }
}

pub(crate) fn since_1970() -> Duration {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default()
}

/// Milliseconds on a clock nobody sets, which goes on while the computer sleeps.
fn boot_ms() -> u64 {
    let mut now = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    // SAFETY: clock_gettime writes only into `now`, which outlives the call.
    unsafe { libc::clock_gettime(libc::CLOCK_BOOTTIME, &mut now) };
    now.tv_sec as u64 * 1000 + now.tv_nsec as u64 / 1_000_000
}

fn seconds_of_day() -> f32 {
    let Ok(since_epoch) = SystemTime::now().duration_since(UNIX_EPOCH) else {
        return 0.0;
    };
    let local = (since_epoch.as_secs() as i64 + local_utc_offset_seconds()).rem_euclid(86_400) as f32;
    local + since_epoch.subsec_nanos() as f32 / 1e9
}

fn local_utc_offset_seconds() -> i64 {
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    let now = unsafe { libc::time(std::ptr::null_mut()) };
    if unsafe { libc::localtime_r(&now, &mut tm) }.is_null() {
        return 0;
    }
    tm.tm_gmtoff
}

fn local_date() -> Option<(i32, i32, i32)> {
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    let now = unsafe { libc::time(std::ptr::null_mut()) };
    // SAFETY: localtime_r writes only into `tm`, which outlives the call.
    if unsafe { libc::localtime_r(&now, &mut tm) }.is_null() {
        return None;
    }
    Some((tm.tm_wday, tm.tm_mday, tm.tm_mon))
}

/// What the orb's amber arc is about besides the battery, in words.
fn trouble(modules: &[ModuleState]) -> Vec<String> {
    modules
        .iter()
        .filter(|m| m.urgent)
        .filter_map(|m| match m.id {
            ModuleId::Network => Some("No network".to_string()),
            ModuleId::Battery | ModuleId::Bluetooth | ModuleId::Audio | ModuleId::Tray(_) | ModuleId::Orb => None,
        })
        .collect()
}

pub fn date_line() -> String {
    const DAYS: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
    const MONTHS: [&str; 12] = [
        "January", "February", "March", "April", "May", "June", "July", "August", "September",
        "October", "November", "December",
    ];
    let Some((wday, mday, mon)) = local_date() else {
        return String::new();
    };
    let day = DAYS.get(wday as usize).copied().unwrap_or("");
    let month = MONTHS.get(mon as usize).copied().unwrap_or("");
    format!("{day} {mday} {month}")
}

pub fn wifi_network(net: &nm::WifiNetwork) -> WifiNetwork {
    WifiNetwork {
        ssid: net.ssid.clone(),
        strength: net.strength,
        secured: net.secured,
        enterprise: net.enterprise,
        frequency_mhz: net.frequency_mhz,
        saved: net.saved,
    }
}

fn nm_network(net: &WifiNetwork) -> nm::WifiNetwork {
    nm::WifiNetwork {
        ssid: net.ssid.clone(),
        strength: net.strength,
        secured: net.secured,
        enterprise: net.enterprise,
        frequency_mhz: net.frequency_mhz,
        saved: net.saved,
    }
}

impl SpatilState {
    /// Runs something the shell does, then what it asked for. It may show, also when it is done
    /// after the shell's own part of a frame.
    pub fn shell_do<R>(&mut self, act: impl FnOnce(&mut Shell) -> R) -> R {
        self.wake("the orb");
        self.shell_feels(act)
    }

    /// The same for each movement of the pointer, which often changes nothing: the caller finds out.
    pub(crate) fn shell_feels<R>(&mut self, act: impl FnOnce(&mut Shell) -> R) -> R {
        self.shell_facts();
        let out = act(&mut self.shell);
        self.run_shell_requests();
        out
    }

    /// The HUD rect of layer-shell's free zone on the shell's output.
    pub fn orb_zone(&self) -> Rectangle<i32, Logical> {
        match self.hud_slot() {
            Some(slot) => layer_map_for_output(&slot.output).non_exclusive_zone(),
            None => Rectangle::default(),
        }
    }

    /// The free zone in the shell's own units.
    pub(crate) fn shell_zone(&self) -> geom::Rect {
        let k = self.shell_divisor();
        let r = self.orb_zone();
        let units = |v: i32| (v as f64 / k).round() as i32;
        geom::Rect::new(units(r.loc.x), units(r.loc.y), units(r.size.w), units(r.size.h))
    }

    /// Whether the pointer may bring a small orb out: not with something in it, as the corner is
    /// also a place to drag to.
    fn reach(&self) -> Reach {
        let grabbed = self.seat.get_pointer().is_some_and(|p| p.is_grabbed());
        if self.cursor.touched && self.touch.elsewhere() {
            Reach::Away
        } else if grabbed || self.pointer_constraint.is_some() || self.handling_a_window() {
            Reach::Busy
        } else {
            Reach::Free
        }
    }

    pub(crate) fn shell_facts(&mut self) {
        let zone = self.shell_zone();
        // A fullscreen window has the whole screen: the orb and all of the HUD stand aside.
        let home = self.orb_slot().map(|p| p.name().to_string()).unwrap_or_default();
        let stands_aside = self.fullscreen_on(&home).is_some();
        let locked = self.session_locked();
        let dimmed = self.idle_dimmed();
        let pointer = self.hud_point(self.pointer_location);
        let focused = !stands_aside && (!self.glasses.shown(&home).is_empty() || self.waits_on_glass(&home));
        let gap = (GAP as f64 / self.shell_divisor()) as f32;
        let shell = &mut self.shell;
        (shell.focused, shell.gap) = (focused, gap);
        shell.now_ms = self.start_time.elapsed().as_secs_f64() * 1000.0;
        shell.seconds_of_day = seconds_of_day();
        shell.timer.now = boot_ms();
        shell.idle_for_ms = self.last_input.elapsed().as_secs_f32() * 1000.0;
        shell.zone = zone;
        shell.pointer = pointer;
        shell.locked = locked;
        shell.stands_aside = stands_aside;
        shell.dimmed = dimmed;
    }

    fn run_shell_requests(&mut self) {
        let requests = std::mem::take(&mut self.shell.requests);
        if requests.is_empty() {
            return;
        }
        for request in requests {
            self.shell_request(request);
        }
        self.fill_shell(&self.shell_modules());
    }

    /// The system as the panels show it; the long lists only for a panel on the surface.
    fn fill_shell(&mut self, modules: &[ModuleState]) {
        self.shell.world = match self.config.scene_graph.scene_mode() {
            SceneMode::Strata => "Strata",
            SceneMode::Aether => "Aether",
        };
        self.shell.module_names = modules
            .iter()
            .map(|m| (m.id.clone(), sanitize(if m.tooltip.is_empty() { &m.label } else { &m.tooltip })))
            .collect();
        self.shell.system.now_playing = self.now_playing.as_ref().map(|now| system::NowPlaying {
            title: now.track.title.clone(),
            artist: now.track.artist.clone(),
            playing: now.playback == Playback::Playing,
            progress: now.progress(),
            lasts_ms: now.lasts_ms(),
        });
        if self.shell.sampled {
            return;
        }
        self.shell.sources = Sources {
            displays: spatil_shell::sample::Source::Live,
            wifi: source(self.net.wifi_available),
            bluetooth: source(self.bt.is_some()),
            sound: source(self.sound.as_ref().is_some_and(|s| !s.sinks.is_empty())),
            battery: source(self.battery_status.is_some()),
            calendar: source(self.calendar.model.is_live()),
            session: source(self.logind.gates.is_some()),
            alerts: source(self.notify.live()),
            capture: spatil_shell::sample::Source::Live,
        };
        self.shell.control = self.live_control_data(modules);
        self.shell.system.sound = self.sound_shown();
        self.shell.system.levels = self.levels_shown();
        self.shell.system.power = self.power_shown();
        self.shell.battery_reads(self.battery_reading());
        self.shell.system.session = system::Session {
            gates: self.logind.gates.map(|g| system::Gates {
                sleep: g.sleep,
                log_out: g.log_out,
                restart: g.restart,
                shut_down: g.shut_down,
            }),
            running: self.logind.running.clone(),
        };
        self.shell.system.privacy = self.privacy_shown();
        if self.shell.card.shows(Panel::Displays) {
            self.shell.system.displays = self.displays_shown();
        }
        if self.shell.card.shows(Panel::Bluetooth) {
            self.shell.system.bluetooth = self.bluetooth_shown();
        }
        if self.shell.card.shows(Panel::Calendar) {
            self.shell.system.calendar = self.calendar_shown();
        }
        if self.shell.card.shows(Panel::Alerts) {
            self.notify.drawn = self.notify.model.view(&Stamp::now());
            self.shell.system.alerts = self.alerts_shown();
        }
    }

    fn sound_shown(&self) -> system::Sound {
        let Some(sound) = self.sound.as_ref() else {
            return system::Sound::default();
        };
        system::Sound {
            outputs: sound
                .sinks
                .iter()
                .map(|s| crate::shell::sample::SoundOutput { name: sanitize(&s.name), icon: s.icon.design_icon() })
                .collect(),
            chosen: sound.default_sink,
            apps: sound.apps.iter().map(|a| (sanitize(&a.name), a.volume)).collect(),
            input: sound.input().map(|i| sanitize(&i.name)),
        }
    }

    fn levels_shown(&mut self) -> system::Levels {
        let master = self.sound.as_ref().and_then(|s| s.master());
        let input = self.sound.as_ref().and_then(|s| s.input());
        let (volume, muted) = match master {
            Some(m) => (m.volume, m.muted),
            None => self.audio_status.as_ref().map_or((0.0, false), |a| (a.volume, false)),
        };
        let (brightness, display) = match self.brightness_target(self.pointer_output().as_deref()) {
            crate::shell::ddc::BrightnessTarget::Ddc(name) => {
                (self.ddc.as_ref().and_then(|d| d.level(&name)).unwrap_or(0.0), self.monitor_label(&name))
            }
            _ => (
                self.backlight.as_ref().map_or(0.0, |b| b.level()),
                match self.backlight.as_ref() {
                    Some(b) if !b.internal => "Display".to_string(),
                    _ => "Built-in display".to_string(),
                },
            ),
        };
        system::Levels {
            volume,
            muted,
            speakers: master.map_or_else(|| "Output".to_string(), |m| sanitize(&m.name)),
            brightness,
            display,
            mic_muted: self.mic_muted(),
            mic: input.map_or_else(|| "Microphone".to_string(), |s| sanitize(&s.name)),
            layout: std::mem::take(&mut self.shell.system.levels.layout),
        }
    }

    fn power_shown(&self) -> system::Power {
        let p = &self.power;
        system::Power {
            headline: power_profiles::headline(p.charge, p.seconds),
            detail: power_profiles::detail(p.charge, p.health),
            modes: match &p.profiles {
                Profiles::Absent => None,
                Profiles::Present { active, available } => Some((active.map(Profile::index), *available)),
            },
            when_empty: p.when_empty.map(|does| match does {
                power_profiles::WhenEmpty::TurnsOff => system::WhenEmpty::TurnsOff,
                power_profiles::WhenEmpty::Sleeps => system::WhenEmpty::Sleeps,
            }),
        }
    }

    fn bluetooth_shown(&self) -> system::Bluetooth {
        let Some(bt) = self.bt.as_ref() else {
            return system::Bluetooth::default();
        };
        let playing: HashSet<String> = self.sound.as_ref().map(|s| s.bluez_playing.iter().cloned().collect()).unwrap_or_default();
        let row = |d: &spatil_services::bluez::Device| {
            let group = match d.group()? {
                Group::Connected => BtState::Connected,
                Group::Paired => BtState::Paired,
                Group::Nearby => BtState::Nearby,
            };
            let (action, enabled) = bt.action(d);
            Some(BtRow {
                id: d.path.clone(),
                group,
                name: d.label(),
                icon: d.icon().name(),
                connected: d.connected,
                detail: d.detail(&playing),
                action,
                enabled,
            })
        };
        system::Bluetooth { devices: bt.devices.iter().filter_map(row).collect(), searching: bt.searching() }
    }

    /// Also tells the providers the range to fill; a no-op until today or the month changes.
    fn calendar_shown(&mut self) -> system::Calendar {
        let now = calendar_model::local_now();
        let today = calendar_model::ical::date_of(now);
        let (year, month) = self.shell.card.calendar.unwrap_or((today.0, today.1));
        self.calendar.sync(today, (year, month));
        let model = &self.calendar.model;
        let shown = |u: calendar_model::Upcoming| crate::shell::sample::CalendarEvent {
            date: u.date,
            start: u.start,
            end: u.end,
            day_label: u.day_label,
            title: u.title,
            detail: u.detail,
            join: u.join,
            link: u.link,
        };
        system::Calendar {
            today,
            events: model.upcoming(now).into_iter().map(shown).collect(),
            picked: self.shell.card.calendar_day.map(|day| (day, model.on_day(day, now).into_iter().map(shown).collect())),
            marked: widgets::month_cells(year, month)
                .into_iter()
                .map(|d| (d.year, d.month, d.day))
                .filter(|date| model.has_events_on(*date))
                .collect(),
        }
    }

    fn shell_request(&mut self, request: Request) {
        match request {
            Request::CardOpened => self.on_card_opened(),
            Request::WorkspaceMenu(id) => self.name_menu_chosen(id),
            Request::PanelOpened(panel) => self.shell_panel_opened(panel),
            Request::Wifi(request) => self.wifi_request(request),
            Request::BluetoothPower(on) => self.set_bluetooth_powered(on),
            Request::BluetoothDevice(path) => self.bluetooth_device_action(path),
            Request::Volume(value) => self.set_slider(Slider::Volume, value),
            Request::Muted(on) => self.mute_volume(if on { Mute::On } else { Mute::Off }),
            Request::MicMuted(on) => self.mute_microphone(if on { Mute::On } else { Mute::Off }),
            Request::Brightness(value) => self.set_slider(Slider::Brightness, value),
            Request::Display(request) => self.display_request(request),
            Request::AppVolume(i, value) => self.set_slider(Slider::App(i), value),
            Request::SoundOutput(i) => self.choose_sound_output(i),
            Request::BatteryNotice(text) => self.battery_notice(text),
            Request::PowerMode(i) => self.set_power_profile(i),
            Request::ReadRunning => self.read_running_commands(),
            Request::Session(command) => self.session_command(command),
            Request::Alerts(request) => match request {
                AlertRequest::ClearAll => self.clear_notifications(),
                AlertRequest::Action(i, action) => self.notification_action(i, action),
                AlertRequest::Body(i) => self.notification_body(i),
                AlertRequest::Expand(i) => self.notification_expand(i),
                AlertRequest::Clear(i) => self.notification_clear(i),
            },
            Request::AlertOpened(id) => self.notification_invoke(id, spatil_services::notify_model::DEFAULT_ACTION),
            Request::Media(request) => self.mpris_request(match request {
                MediaRequest::PlayPause => MprisRequest::PlayPause,
                MediaRequest::Next => MprisRequest::Next,
                MediaRequest::Volume(step) => return self.mpris_request(|bus| MprisRequest::Volume(bus, step)),
            }),
            Request::OpenLink(link) => crate::shell::calendar::open_link(&link),
            Request::PrivacyStop(i) => self.privacy_stop(i),
            Request::PrivacyFly(i) => self.privacy_fly(i),
            Request::StopSharing => self.stop_sharing(),
            Request::Launch(id) => self.launch_module(&id),
            Request::Settings => self.launch_settings(),
            Request::KeepAwake(on) => self.set_keep_awake(on),
            Request::NightLight(on) => self.set_night_light(on),
            Request::ToggleScene => self.toggle_scene(),
            Request::SaveCorner(corner) => {
                let mut state = SessionState::load();
                state.shell.orb_corner = Some(corner.as_str().to_string());
                state.shell.orb_output = self.orb_slot().map(|s| s.name().to_string());
                state.save();
            }
            Request::Capture => {
                let (set, delay) = (&self.shell.capture, self.shell.capture_delay_s());
                let purpose = Purpose::Picture { copy: set.clipboard };
                let wanted = Wanted { target: set.target, delay: Duration::from_secs(delay.into()), cursor: set.cursor, purpose };
                self.want_picture(wanted);
            }
            Request::Record => {
                let (set, delay) = (&self.shell.capture.video, self.shell.video_delay_s());
                let purpose = Purpose::Record { sound: set.sound, by_key: false };
                let wanted = Wanted { target: set.target, delay: Duration::from_secs(delay.into()), cursor: set.cursor, purpose };
                self.want_picture(wanted);
            }
            Request::StopRecording => self.stop_recording(),
            Request::OpenRecording => {
                self.shell.show_recording_side();
                self.open_when_home(Panel::Capture);
            }
            Request::SaveCapture => {
                let (set, delay_s) = (self.shell.capture.clone(), self.shell.capture_delay_s());
                let mut state = SessionState::load();
                (state.capture.target, state.capture.delay_s) = (set.target.key().to_string(), delay_s);
                (state.capture.cursor, state.capture.clipboard) = (set.cursor, set.clipboard);
                let (video, saved) = (&set.video, &mut state.capture.recording);
                (saved.target, saved.delay_s) = (video.target.key().to_string(), self.shell.video_delay_s());
                (saved.cursor, saved.sound) = (video.cursor, video.sound.key().to_string());
                state.save();
            }
            Request::AppDrawer => self.toggle_drawer(),
            Request::StepVolume(up) => self.volume_step(up),
            Request::TrayPressed { id, menu } => {
                let action = if menu { crate::shell::module::ModuleAction::Context } else { crate::shell::module::ModuleAction::Activate };
                let [x, y, w, h] = self.shell.module_rect(&id).unwrap_or_default();
                self.module_action(&id, action, smithay::utils::Point::from(((x + w * 0.5) as f64, (y + h * 0.5) as f64)));
            }
            Request::OpenApp { id, shelf, icon } => self.open_app(&id, shelf, icon),
            Request::GoToWindow(id) => self.found_window(id),
            Request::GoToWorkspace(number) => self.go_to_village(number),
            Request::OpenPanel(panel) => {
                if panel == Panel::Capture {
                    self.shell.show_screenshot_side();
                }
                self.open_when_home(panel);
            }
            Request::Pins(pins) => self.save_pins(pins),
            Request::MenuEvent { bus, path, id } => self.send_menu_event(bus, path, id),
            // Nothing to undo until the agent exists, and nothing behind the sample data.
            Request::AgentUndo | Request::Sampled(_) => {}
        }
    }

    fn shell_panel_opened(&mut self, panel: Panel) {
        match panel {
            Panel::Wifi => self.scan_while_open(),
            Panel::Bluetooth => self.discover_while_open(),
            Panel::Session => self.logind_send(LogindRequest::RefreshGates),
            _ => {}
        }
    }

    /// RequestScan now and every 15s while the Wi-Fi panel stays open.
    fn scan_while_open(&mut self) {
        if self.shell.sampled || self.net_requests.is_none() {
            return;
        }
        self.network_request(NetRequest::Scan);
        if self.wifi_scan.is_some() {
            return;
        }
        let timer = Timer::from_duration(SCAN_EVERY);
        let token = self.loop_handle.insert_source(timer, |_, _, state: &mut SpatilState| {
            if state.shell.orb_expanded() && state.shell.card.top() == Panel::Wifi {
                state.network_request(NetRequest::Scan);
                TimeoutAction::ToDuration(SCAN_EVERY)
            } else {
                state.wifi_scan = None;
                TimeoutAction::Drop
            }
        });
        match token {
            Ok(token) => self.wifi_scan = Some(token),
            Err(err) => tracing::warn!("could not start the Wi-Fi rescan timer: {err}"),
        }
    }

    /// StartDiscovery now; StopDiscovery once the Bluetooth panel is no longer on top.
    fn discover_while_open(&mut self) {
        if self.shell.sampled || self.bt_requests.is_none() {
            return;
        }
        self.bluetooth_request(BtRequest::StartDiscovery);
        if self.bt_discovery.is_some() {
            return;
        }
        let timer = Timer::from_duration(DISCOVERY_CHECK);
        let token = self.loop_handle.insert_source(timer, |_, _, state: &mut SpatilState| {
            if state.shell.orb_expanded() && state.shell.card.top() == Panel::Bluetooth {
                TimeoutAction::ToDuration(DISCOVERY_CHECK)
            } else {
                state.bluetooth_request(BtRequest::StopDiscovery);
                state.bt_discovery = None;
                TimeoutAction::Drop
            }
        });
        match token {
            Ok(token) => self.bt_discovery = Some(token),
            Err(err) => tracing::warn!("could not start the Bluetooth discovery timer: {err}"),
        }
    }

    fn wifi_request(&mut self, request: WifiRequest) {
        let request = match request {
            WifiRequest::Power(on) => return self.set_wireless_enabled(on),
            WifiRequest::Disconnect => {
                if !self.shell.sampled && self.net.connecting {
                    self.net.current = None;
                    self.net.connecting = false;
                }
                NetRequest::Disconnect
            }
            WifiRequest::Saved(net) => {
                self.wifi_begin(&net);
                NetRequest::ActivateSaved(net.ssid)
            }
            WifiRequest::Join { network, password } => {
                self.wifi_begin(&network);
                NetRequest::Connect { ssid: network.ssid, psk: password }
            }
        };
        self.network_request(request);
    }

    /// The current-network group shows `net` as "Connecting…" at once; NetworkManager's
    /// state replaces it as soon as the worker hears back.
    fn wifi_begin(&mut self, net: &WifiNetwork) {
        if !self.shell.sampled {
            self.net.current = Some(nm_network(net));
            self.net.connecting = true;
        }
    }

    /// Disconnect, Connect or Pair; the button turns "Connecting…"/"Pairing…" at once.
    fn bluetooth_device_action(&mut self, path: String) {
        let Some(bt) = self.bt.as_ref() else { return };
        let Some(device) = bt.devices.iter().find(|d| d.path == path) else { return };
        if bt.pending.contains_key(&path) {
            return;
        }
        // The worker marks it pending and publishes before calling, so the button turns at once.
        let request = match device.group() {
            Some(Group::Connected) => BtRequest::Disconnect(path),
            Some(Group::Paired) => BtRequest::Connect(path),
            _ => BtRequest::Pair(path),
        };
        self.bluetooth_request(request);
    }

    fn choose_sound_output(&mut self, i: usize) {
        let Some(sound) = self.sound.as_mut() else {
            return;
        };
        let Some(id) = sound.sinks.get(i).map(|s| s.id) else {
            return;
        };
        sound.default_sink = Some(i);
        self.refresh_sound();
        self.sound_request(SoundRequest::SetDefault(id));
    }

    /// Optimistic: the segment moves now; the worker republishes the daemon's state on a refusal.
    fn set_power_profile(&mut self, i: usize) {
        let Some(&profile) = Profile::ALL.get(i) else { return };
        if !self.power.profiles.can_set(profile) {
            return;
        }
        let Some(requests) = self.power_requests.as_ref() else { return };
        if requests.send(PowerRequest::SetProfile(profile)).is_err() {
            return;
        }
        if let Profiles::Present { active, .. } = &mut self.power.profiles {
            *active = Some(profile);
        }
    }

    /// A module's own settings application, shown spotlit.
    pub fn launch_module(&mut self, id: &ModuleId) {
        match crate::shell::launch::resolve(id, &self.config.shell) {
            Some(command) => {
                if crate::shell::launch::spawn(&command) {
                    self.expect_centred_window();
                    self.shell.close_orb();
                }
            }
            None => tracing::warn!("{}", crate::shell::launch::describe_missing(id)),
        }
    }

    /// The orb's corner and the Capture panel, as they were left.
    pub fn restore_shell(&mut self, state: &SessionState) {
        self.hud_output = state.shell.orb_output.clone();
        self.restore_capture(&state.capture);
        let Some(name) = state.shell.orb_corner.as_deref() else {
            return;
        };
        match Corner::parse(name) {
            Some(corner) => self.shell.preview_orb_corner(corner),
            None => tracing::warn!("ignoring unknown saved orb_corner {name:?}"),
        }
    }

    pub fn forget_orb_corner(&mut self) {
        if self.shell.unpin_orb_corner() {
            let mut state = SessionState::load();
            state.shell.orb_corner = None;
            state.shell.orb_output = None;
            state.save();
            self.hud_output = None;
        }
    }

    /// A Level change: shows or updates the strip and the dial for `kind`.
    pub fn show_level(&mut self, kind: LevelKind, pinned: Option<(f32, bool)>) {
        self.read_level(kind);
        self.shell_do(|f| f.show_level(kind, pinned));
    }

    /// `level` over IPC: a kind by name, with its value and mute.
    pub fn level_command(&mut self, kind: &str, args: &[f32]) -> bool {
        if let Some(kind) = LevelKind::parse(kind) {
            self.read_level(kind);
        }
        self.shell_do(|f| f.level_command(kind, args))
    }

    /// Level reads the system now rather than at the next frame.
    fn read_level(&mut self, kind: LevelKind) {
        if kind == LevelKind::Layout && !self.shell.sampled {
            self.shell.system.levels.layout = self.current_layout();
        }
        self.fill_shell(&self.shell_modules());
    }

    /// The active xkb layout's name and its short code.
    pub fn current_layout(&mut self) -> (String, String) {
        let Some(keyboard) = self.seat.get_keyboard() else {
            return (String::new(), String::new());
        };
        let (name, index) = keyboard.with_xkb_state(self, |ctx| {
            let xkb = ctx.xkb().lock().unwrap();
            let layout = xkb.active_layout();
            (xkb.layout_name(layout).to_string(), layout.0 as usize)
        });
        let code = crate::shell::level::layout_code(&self.config.keyboard.xkb_layout, index, &name);
        (name, code)
    }

    pub fn tick_shell(&mut self, dt_ms: f32) -> Next {
        self.sync_hud();
        let uploads = Next::moving(self.tick_apps());
        let repeats = self.tick_drawer().or(self.tick_control_centre()).or(self.tick_password_host()).or(self.tick_closing_host(dt_ms));
        self.tick_notifications();
        let modules = self.shell_modules();
        self.shell_facts();
        self.fill_shell(&modules);
        self.show_what_is_open();
        self.shell.reach = self.reach();
        let was_whole = self.shell.orb_whole();
        let mut next = self.shell.tick_orb(dt_ms);
        let mut again = false;
        if self.drawer_crossed() | self.password_crossed() {
            self.sync_hud();
            self.shell_facts();
            next = next.or(self.shell.tick_orb(0.0));
            again = true;
        }
        if self.shell.focused && self.shell.orb_whole() != was_whole && self.shell.reach == Reach::Free {
            self.point_if_still();
            again = true;
        }
        self.cursor_hidden = self.shell.flight.is_some();
        self.cursor.flight = self.shell.flight.map(|flight| FlightCursor {
            pos: flight.cursor_pos,
            alpha: flight.arrow_alpha,
            angle: flight.arrow_angle,
            shrink: flight.arrow_shrink,
        });
        self.sync_module_icons(&modules);
        self.shell.trouble = trouble(&modules);
        self.show_shell();
        next = next.or(self.shell.tick_tooltip(dt_ms)).or(self.shell.tick_chooser(dt_ms)).or(self.shell.tick_menu(dt_ms));
        // What it asks for shows with the next frame.
        again |= !self.shell.requests.is_empty();
        self.run_shell_requests();
        // The shell counts on its own clock, which starts with ours.
        let moment = |ms: f64| self.start_time + Duration::from_secs_f64(ms.max(0.0) / 1000.0);
        next.map(moment).or(uploads).or(repeats).or(Next::moving(again))
    }

    /// Hands the shell as it stands to the renderer.
    pub(crate) fn show_shell(&mut self) {
        let hud = &mut self.wgpu_state.hud;
        hud.panels.clear();
        hud.text_runs.clear();
        hud.segments.clear();
        self.shell.draw(hud);
        self.wgpu_state.private = self.shell.draw_private(hud);
        self.wgpu_state.orb_frame = self.shell.frame.clone().filter(|_| self.wgpu_state.private.is_none());
        self.wgpu_state.gap_lines = self.shell.gap_lines();
        let (on, dim) = match self.shell.password.out() {
            true => (self.password_output(), self.shell.password_dim()),
            false => (self.drawer_output(), self.shell.drawer_dim()),
        };
        self.wgpu_state.drawer_dim = (on.unwrap_or_default(), dim);
    }

    /// The orb as IPC and bug bundles report it, with what only the compositor knows.
    pub fn orb_report(&self) -> serde_json::Value {
        let mut report = self.shell.orb_report();
        report["idle_for_ms"] = (self.last_input.elapsed().as_millis() as u64).into();
        report["seconds_of_day"] = seconds_of_day().into();
        report["notifications"] = self.notify_report();
        report["crown"]["now_playing"] = self.now_playing.as_ref().map(|n| n.report()).into();
        report["capture"] = self.choosing_report();
        report["output"] = self.orb_slot().map(|s| s.name().to_string()).into();
        report["closing"]["now"] = self.closing_report();
        report["password"]["output"] = self.hud_slot().filter(|_| self.shell.password.out()).map(|s| s.name().to_string()).into();
        report["drawer"]["output"] = self.hud_slot().filter(|_| self.shell.drawer.out()).map(|s| s.name().to_string()).into();
        report
    }

    pub fn text_report(&self) -> serde_json::Value {
        let mut report = self.shell.text_report(&self.wgpu_state.hud);
        report["modules"] = self
            .shell_modules()
            .iter()
            .map(|m| serde_json::json!({ "id": m.id.key(), "label": m.label, "tooltip": m.tooltip }))
            .collect::<Vec<_>>()
            .into();
        report
    }
}
