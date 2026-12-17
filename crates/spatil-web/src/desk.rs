//! Familiar's host on the page: a sample desk, the page's input, and what its clicks do here.

use serde::{Deserialize, Serialize};
use spatil_config::{Corner, SpatilConfig};
use spatil_familiar::agent::{AgentPhase, Script};
use spatil_familiar::banner::BannerButton;
use spatil_familiar::card::{Panel, Slider, Target};
use spatil_familiar::control::{TrayEntry, WifiNetwork};
use spatil_familiar::geom::{Point, Rect};
use spatil_familiar::level::LevelKind;
use spatil_familiar::module::ModuleId;
use spatil_familiar::sample::{self, BtState, CalendarEvent, DemoWindow, LoneWindow, MapView, MapWindow, WindowGroup};
use spatil_familiar::system::{MediaRequest, NowPlaying, Request, Sampled, WifiRequest};
use spatil_familiar::Familiar;
use spatil_hud::menu::{MenuNode, Toggle};
use spatil_hud::widgets::{self, InputKey};

/// The closed orb's gap to the screen's edges, right and bottom; the card stands 12 further out.
const INSET: (i32, i32) = (44, 36);
/// The same at the top, below the page's own heading.
const TOP: i32 = 76;
const MARGIN: f32 = 20.0;
const CARD_W: i32 = 380;
const JOIN_MS: f64 = 1100.0;
/// A scroll step on the orb, in volume.
const VOLUME_STEP: f32 = 0.05;
/// How long the played hold lasts, and how long its plan waits before the script does it.
const HOLD_MS: f64 = 4600.0;
const READ_MS: f64 = 2600.0;
const STEP_MS: f32 = 1000.0 / 60.0;
/// With motion reduced, a change is played this far ahead before it is drawn.
const CUT_STEPS: usize = 48;

pub const TRAY: [(&str, &str); 3] = [("cloud", "tray-cloud"), ("chat", "tray-chat"), ("shield", "tray-shield")];
pub const SITE_ICON: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="#C9CFD8" stroke-width="1.8" stroke-linecap="round"><path d="M5 7h14M5 12h14M5 17h9"/></svg>"##;

/// Title, artist and length, s.
const TRACKS: [(&str, &str, f32); 3] =
    [("Slow Afternoon", "Lua Ensemble", 214.0), ("Night Ferry", "Mtwapa Trio", 187.0), ("Paper Lanterns", "Ito & Wren", 241.0)];

pub fn clipboard_script() -> Script {
    Script {
        said: "Find the link I copied before lunch".to_string(),
        steps: Vec::new(),
        answer: "It's back on your clipboard: smithay.github.io, copied at 11:48.".to_string(),
    }
}

/// What the page is asked to do, or told has happened.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Event {
    SiteMenu,
    Settings,
    ToggleScene,
    NightLight { on: bool },
    KeepAwake { on: bool },
    Corner { corner: &'static str },
    /// Fly to one of the page's panes, by its index.
    Pane { pane: usize },
    /// Bring a group of panes here, by their indexes.
    Panes { panes: Vec<usize> },
    SpreadOut,
    Phase { phase: &'static str },
    /// The agent began a step of its plan, counted from 1.
    Step { step: usize },
    Undo,
    Say { text: String },
}

#[derive(Debug, Clone, Deserialize)]
pub struct PageWindow {
    pub pane: usize,
    pub app: String,
    pub title: String,
    /// Where it stands from the eye, in the Map's 300 × 300 floor.
    pub at: [f32; 2],
    #[serde(default)]
    pub turn: f32,
    #[serde(default)]
    pub focused: bool,
}

#[derive(Debug, Clone, Deserialize)]
pub struct PageGroup {
    pub name: String,
    #[serde(rename = "where")]
    pub place: String,
    pub windows: Vec<PageWindow>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct PageWindows {
    pub groups: Vec<PageGroup>,
    pub lone: Vec<PageWindow>,
}

/// The visitor's clock: seconds since midnight and the date.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Clock {
    pub seconds: f32,
    pub date: (i32, u32, u32),
}

/// The scripted exchange being played without the visitor's own hold.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Playing {
    Holding { until: f64 },
    Reading { until: f64 },
    /// The rest plays itself.
    Along,
}

pub struct Desk {
    pub familiar: Familiar,
    pub cut: bool,
    events: Vec<Event>,
    windows: PageWindows,
    track: usize,
    played: f32,
    joining: Option<(f64, WifiNetwork)>,
    playing: Option<Playing>,
    focus_chat: bool,
    sync_paused: bool,
    vpn: usize,
    phase: AgentPhase,
    step: usize,
    now_ms: f64,
    date: Option<(i32, u32, u32)>,
    /// Something was pressed, opened or said since the last frame.
    changed: bool,
}

impl Desk {
    pub fn new() -> Self {
        let mut config = SpatilConfig::default();
        config.shell.familiar_margin = MARGIN;
        let mut familiar = Familiar::new(&config);
        familiar.use_samples();
        familiar.card.keep_awake = true;
        familiar.demo.confirm = None;
        // A click joins every sample network: the page never asks for a password.
        for net in &mut familiar.control.networks {
            net.saved = true;
        }
        familiar.control.tray = std::iter::once("site")
            .chain(TRAY.iter().map(|t| t.0))
            .map(|key| TrayEntry { key: format!("dest:page:{key}"), module: Some(ModuleId::Tray(key.to_string())) })
            .collect();
        familiar.module_names = [("site", "This site's menu"), ("cloud", "Files"), ("chat", "Messages"), ("shield", "VPN")]
            .map(|(key, name)| (ModuleId::Tray(key.to_string()), name.to_string()))
            .to_vec();
        Self {
            familiar,
            cut: false,
            events: Vec::new(),
            windows: PageWindows::default(),
            track: 0,
            played: 0.0,
            joining: None,
            playing: None,
            focus_chat: false,
            sync_paused: false,
            vpn: 0,
            phase: AgentPhase::Idle,
            step: 0,
            now_ms: 0.0,
            date: None,
            changed: true,
        }
    }

    /// The screen Familiar has, in its own pixels.
    pub fn resize(&mut self, width: f32, height: f32) {
        let m = MARGIN as i32;
        let (w, h) = (width.round() as i32, height.round() as i32);
        // On a phone the card has the whole width, so it stands in the middle of it.
        let inset = INSET.0.min((w - CARD_W) / 2 + 12).max(0);
        let (left, top) = (inset - m, TOP - m);
        self.familiar.zone = Rect::new(left, top, w - left * 2, h - top - (INSET.1 - m));
        self.changed = true;
    }

    pub fn set_clock(&mut self, clock: Clock) {
        self.familiar.seconds_of_day = clock.seconds;
        if self.date != Some(clock.date) {
            self.date = Some(clock.date);
            self.familiar.control.date = date_line(clock.date);
            (self.familiar.demo.today, self.familiar.demo.events) = (clock.date, agenda(clock));
        }
    }

    /// The panes the Windows and Map panels show.
    pub fn set_windows(&mut self, windows: PageWindows) {
        let demo = &mut self.familiar.demo;
        demo.groups = windows
            .groups
            .iter()
            .enumerate()
            .map(|(g, group)| WindowGroup {
                name: group.name.clone(),
                where_: group.place.clone(),
                arrow: (g > 0).then_some("arrow-down"),
                windows: group
                    .windows
                    .iter()
                    .enumerate()
                    .map(|(i, w)| DemoWindow {
                        app: w.app.clone(),
                        title: w.title.clone(),
                        yaw: if g == 0 { [14.0, 0.0, -14.0][i.min(2)] } else { 0.0 },
                        focused: w.focused,
                    })
                    .collect(),
                apps: if g == 0 { String::new() } else { group.windows.iter().map(|w| w.app.as_str()).collect::<Vec<_>>().join(" · ") },
            })
            .collect();
        demo.lone = windows
            .lone
            .iter()
            .map(|w| {
                let left = w.at[0] < 150.0;
                LoneWindow {
                    app: w.app.clone(),
                    title: w.title.clone(),
                    direction: if left { "Left" } else { "Far right" }.to_string(),
                    arrow: if left { "arrow-left" } else { "arrow-right" },
                }
            })
            .collect();
        demo.views = windows.groups.iter().map(|g| MapView { name: g.name.clone() }).collect();
        demo.view = 0;
        demo.map_windows = map_panes(&windows)
            .map(|(g, w)| MapWindow {
                group: windows.groups.get(g).map_or(&w.app, |g| &g.name).clone(),
                at: w.at,
                turn: w.turn,
                size: [44.0, 30.0],
                color: if w.focused { "#252A33" } else if g == 0 { "#2C323C" } else { "#20242B" },
                focused: w.focused,
            })
            .collect();
        self.windows = windows;
        self.changed = true;
    }

    pub fn set_aether(&mut self, aether: bool) {
        self.familiar.world = if aether { "Aether" } else { "Strata" };
        self.changed = true;
    }

    /// The page's accent and clock, from the same config the settings pane edits.
    pub fn configure(&mut self, config: &SpatilConfig) {
        let mut config = config.clone();
        config.shell.familiar_margin = MARGIN;
        config.shell.familiar_enabled = true;
        self.familiar.configure(&config);
        self.changed = true;
    }

    pub fn take_events(&mut self) -> Vec<Event> {
        std::mem::take(&mut self.events)
    }

    // ---- what the page opens ----

    pub fn open(&mut self) {
        self.act(|f| {
            f.open_orb();
            while f.card.back() {}
        });
    }

    /// Opens the card at one of its panels, by the panel's own name.
    pub fn open_panel(&mut self, name: &str) {
        const PANELS: [Panel; 10] = [
            Panel::Wifi,
            Panel::Bluetooth,
            Panel::Sound,
            Panel::Battery,
            Panel::Session,
            Panel::Capture,
            Panel::Alerts,
            Panel::Calendar,
            Panel::Windows,
            Panel::Map,
        ];
        self.open();
        if let Some(panel) = PANELS.into_iter().find(|p| format!("{p:?}").eq_ignore_ascii_case(name)) {
            self.act(|f| f.card_push(panel));
        }
    }

    /// The plan the agent shows before anything moves, one layer into the card.
    pub fn open_plan(&mut self) {
        self.end_exchange();
        self.act(|f| {
            f.open_orb();
            while f.card.back() {}
            f.card_push(Panel::AgentPlan);
        });
    }

    pub fn close(&mut self) {
        self.act(|f| {
            f.close_menu();
            f.close_orb();
        });
    }

    pub fn notify(&mut self) {
        self.act(|f| {
            f.close_orb();
            f.demo_alert();
        });
    }

    /// Starts a track, or stops showing one.
    pub fn play(&mut self, on: bool) {
        self.act(|_| {});
        self.familiar.system.now_playing = on.then(|| now_playing(self.track, 0.0));
        self.played = 0.0;
        if on {
            self.familiar.flash_crown();
        }
    }

    pub fn volume_step(&mut self, steps: f32) {
        self.act(|f| {
            let volume = f.control.volume + VOLUME_STEP * steps;
            f.set_slider(Slider::Volume, volume);
            f.show_level(LevelKind::Volume, None);
        });
    }

    /// Plays an exchange by itself: the orb held, let go, and the plan done.
    pub fn play_exchange(&mut self, clipboard: bool) {
        self.end_exchange();
        self.familiar.agent.set_script(if clipboard { clipboard_script() } else { Script::default() });
        self.familiar.agent.resume(AgentPhase::Listening);
        let words = self.familiar.agent.script.said.split(' ').count() as f64;
        let until = self.now_ms + (words * 215.0 + 500.0).min(HOLD_MS);
        self.playing = Some(Playing::Holding { until });
        self.changed = true;
    }

    /// The next hold of the orb plays this exchange.
    pub fn set_exchange(&mut self, clipboard: bool) {
        let script = if clipboard { clipboard_script() } else { Script::default() };
        if self.familiar.agent.script != script {
            self.familiar.agent.set_script(script);
        }
    }

    /// Stops the agent wherever it is.
    pub fn end_exchange(&mut self) {
        self.playing = None;
        self.familiar.card.ask = Default::default();
        self.familiar.agent.resume(AgentPhase::Idle);
        self.changed = true;
    }

    // ---- input ----

    /// The pointer is at `p`; true if it is over any of Familiar.
    pub fn motion(&mut self, p: Point) -> bool {
        let before = (self.familiar.card.hovered.clone(), self.familiar.menu_highlighted());
        let hover = self.act(|f| {
            f.pointer = p;
            let hover = f.pointer_hover(p);
            f.orb_drag_motion(p);
            hover
        });
        self.changed = before != (self.familiar.card.hovered.clone(), self.familiar.menu_highlighted()) || self.familiar.orb_dragging() || self.familiar.card.dragging.is_some();
        hover.over_hud || self.familiar.orb_dragging()
    }

    /// A press; false if it landed on the page.
    pub fn press(&mut self, p: Point, right: bool) -> bool {
        self.familiar.pointer = p;
        self.changed = true;
        if self.familiar.menu_is_open() {
            self.act(|f| f.menu_press(p));
            return true;
        }
        if !right && self.act(|f| f.crown_press(p)) {
            return true;
        }
        let f = &self.familiar;
        if f.level_contains(p) && !f.orb_contains(p) {
            return true;
        }
        if let Some(ModuleId::Tray(key)) = f.module_at(p) {
            self.tray_press(&key);
            return true;
        }
        if self.act(|f| f.card_press(p)) || self.act(|f| f.banner_press(p)) {
            return true;
        }
        // The visitor's own hand on the orb takes over from a played exchange.
        if self.familiar.orb_contains(p) && self.playing.take().is_some() && self.familiar.agent.phase() != AgentPhase::Answering {
            self.end_exchange();
        }
        !right && self.act(|f| f.orb_press(p))
    }

    pub fn release(&mut self, p: Point) -> bool {
        self.familiar.pointer = p;
        self.changed = true;
        self.act(|f| f.orb_release() || f.card_release())
    }

    /// A wheel turned `notches` up.
    pub fn scroll(&mut self, p: Point, notches: f32) -> bool {
        self.familiar.pointer = p;
        if self.familiar.orb_contains(p) {
            self.volume_step(notches);
            return true;
        }
        self.changed = true;
        // Over a card with nothing to scroll, the wheel still moves the page.
        self.act(|f| {
            let scrolls = f.card.top() == Panel::Wifi || matches!(f.card.hits.at(p), Some(Target::Slider(_)));
            f.crown_scroll(p, notches) || (scrolls && f.card_scroll(p, notches))
        })
    }

    /// A key by its DOM name; false if the page should have it.
    pub fn key(&mut self, key: &str, shift: bool) -> bool {
        let printable = (key.chars().count() == 1).then_some(key);
        let used = self.act(|f| {
            if f.menu_is_open() {
                match key {
                    "Escape" => {
                        if !f.menu_back() {
                            f.close_menu();
                        }
                    }
                    "ArrowUp" => f.menu_step(-1),
                    "ArrowDown" => f.menu_step(1),
                    "Tab" => f.menu_step(if shift { -1 } else { 1 }),
                    "ArrowLeft" => {
                        f.menu_back();
                    }
                    "ArrowRight" | "Enter" | " " => {
                        if let Some(i) = f.menu_highlighted() {
                            f.menu_activate(i);
                        }
                    }
                    "Home" => f.menu_home(false),
                    "End" => f.menu_home(true),
                    _ => return false,
                }
                return true;
            }
            if f.hud_input_focused() {
                let edit = match key {
                    "Enter" => InputKey::Enter,
                    "Escape" => InputKey::Escape,
                    "Backspace" => InputKey::Backspace,
                    "Delete" => InputKey::Delete,
                    "ArrowLeft" => InputKey::Left,
                    "ArrowRight" => InputKey::Right,
                    "Home" => InputKey::Home,
                    "End" => InputKey::End,
                    _ => {
                        let Some(text) = printable else { return false };
                        f.hud_input_text(text);
                        return true;
                    }
                };
                f.hud_input_key(edit);
                return true;
            }
            if f.agent.phase() == AgentPhase::Listening {
                if key == "Escape" {
                    return f.cancel_listening();
                }
                if let Some(text) = printable {
                    f.type_while_listening(text);
                    return true;
                }
            }
            if f.orb_expanded() && key == "Escape" {
                f.card_escape();
                return true;
            }
            false
        });
        if used {
            self.playing = None;
        }
        self.changed |= used;
        used
    }

    fn act<R>(&mut self, act: impl FnOnce(&mut Familiar) -> R) -> R {
        let out = act(&mut self.familiar);
        self.run_requests();
        self.changed = true;
        out
    }

    fn run_requests(&mut self) {
        for request in std::mem::take(&mut self.familiar.requests) {
            self.request(request);
        }
    }

    fn request(&mut self, request: Request) {
        let f = &mut self.familiar;
        match request {
            Request::Wifi(WifiRequest::Disconnect) => {
                self.joining = None;
                f.control.wifi_connecting = false;
                leave_network(f);
            }
            Request::Wifi(WifiRequest::Saved(network) | WifiRequest::Join { network, .. }) => {
                leave_network(f);
                f.control.networks.retain(|n| n.ssid != network.ssid);
                f.control.current = Some(network.clone());
                f.control.wifi_connecting = true;
                self.joining = Some((self.now_ms + JOIN_MS, network));
            }
            Request::NightLight(on) => {
                f.card.night_light = on;
                self.events.push(Event::NightLight { on });
            }
            Request::KeepAwake(on) => {
                f.card.keep_awake = on;
                self.events.push(Event::KeepAwake { on });
            }
            Request::ToggleScene => self.events.push(Event::ToggleScene),
            Request::Settings => {
                f.close_orb();
                self.events.push(Event::Settings);
            }
            Request::SaveCorner(corner) => self.events.push(Event::Corner { corner: corner.as_str() }),
            Request::Media(media) => self.media(media),
            Request::MenuEvent { path, id, .. } => self.menu_event(&path, id),
            Request::Launch(module) => {
                let name = if module == ModuleId::Bluetooth { "Bluetooth" } else { "network" };
                self.would(format!("open your {name} settings"));
            }
            Request::Session(_) | Request::OpenLink(_) => {}
            Request::AgentUndo => self.events.push(Event::Undo),
            Request::Sampled(act) => self.sampled(act),
            _ => {}
        }
    }

    fn would(&mut self, does: String) {
        let text = format!("On your desk, this would {does}.");
        if self.familiar.orb_expanded() {
            self.familiar.card_message(text);
        } else {
            self.events.push(Event::Say { text });
        }
    }

    fn sampled(&mut self, act: Sampled) {
        let windows = &self.windows;
        let group = |g: usize| windows.groups.get(g).map(|g| Event::Panes { panes: g.windows.iter().map(|w| w.pane).collect() });
        let fly = |w: Option<&PageWindow>| w.map(|w| Event::Pane { pane: w.pane });
        let event = match act {
            Sampled::Would(does) => return self.would(does),
            Sampled::SaveView => return self.would("keep this view here".to_string()),
            Sampled::Window(g, i) => fly(windows.groups.get(g).and_then(|g| g.windows.get(i))),
            Sampled::Lone(i) => fly(windows.lone.get(i)),
            Sampled::MapWindow(i) => fly(map_panes(windows).nth(i).map(|(_, w)| w)),
            Sampled::Group(g) | Sampled::MapView(g) => group(g),
            Sampled::SpreadOut => Some(Event::SpreadOut),
        };
        self.events.extend(event);
    }

    fn media(&mut self, request: MediaRequest) {
        match request {
            MediaRequest::PlayPause => {
                if let Some(now) = self.familiar.system.now_playing.as_mut() {
                    now.playing = !now.playing;
                }
            }
            MediaRequest::Next => {
                self.track = (self.track + 1) % TRACKS.len();
                self.played = 0.0;
                self.familiar.system.now_playing = Some(now_playing(self.track, 0.0));
            }
            MediaRequest::Volume(step) => {
                let volume = self.familiar.control.volume + step as f32;
                self.familiar.set_slider(Slider::Volume, volume);
                self.familiar.show_level(LevelKind::Volume, None);
            }
        }
    }

    // ---- the tray ----

    fn tray_press(&mut self, key: &str) {
        if key == "site" {
            self.familiar.close_orb();
            self.events.push(Event::SiteMenu);
            return;
        }
        let Some(anchor) = self.familiar.module_rect(&ModuleId::Tray(key.to_string())) else { return };
        let root = self.tray_menu(key);
        self.familiar.open_menu(key.to_string(), "page".to_string(), key.to_string(), root, anchor);
    }

    fn tray_menu(&self, key: &str) -> MenuNode {
        let item = |id: i32, label: &str| MenuNode { id, label: label.to_string(), ..MenuNode::default() };
        let off = |label: &str| MenuNode { enabled: false, ..item(0, label) };
        let line = MenuNode { separator: true, enabled: false, ..item(0, "") };
        let check = |id, label: &str, on| MenuNode { toggle: Some(Toggle::Checkmark(on)), ..item(id, label) };
        let children = match key {
            "cloud" => vec![
                off(if self.sync_paused { "Syncing is paused" } else { "Everything is up to date" }),
                line,
                item(1, "Open the folder"),
                check(2, "Pause syncing", self.sync_paused),
            ],
            "chat" => vec![item(1, "Open Messages"), check(2, "Do not disturb", self.focus_chat), line, item(3, "Quit")],
            _ => {
                let place = |id: usize, label: &str| MenuNode { toggle: Some(Toggle::Radio(self.vpn == id)), ..item(10 + id as i32, label) };
                let places = vec![place(0, "Off"), place(1, "Nairobi"), place(2, "Reykjavík")];
                vec![MenuNode { submenu: true, children: places, ..item(1, "Connect through") }, line, item(3, "Quit")]
            }
        };
        MenuNode { submenu: true, children, ..MenuNode::default() }
    }

    fn menu_event(&mut self, key: &str, id: i32) {
        match (key, id) {
            ("cloud", 2) => self.sync_paused = !self.sync_paused,
            ("chat", 2) => self.focus_chat = !self.focus_chat,
            ("shield", 10..=12) => self.vpn = (id - 10) as usize,
            ("cloud", _) => self.would("open your files".to_string()),
            (_, 3) => self.would("quit that app".to_string()),
            _ => self.would("open that app".to_string()),
        }
    }

    // ---- time ----

    pub fn tick(&mut self, now_ms: f64) {
        let elapsed = if self.now_ms > 0.0 { (now_ms - self.now_ms).max(0.0) as f32 } else { STEP_MS };
        // What starts after a rest starts from its first frame.
        let dt = if self.changed && elapsed > 50.0 { STEP_MS } else { elapsed.min(250.0) };
        self.now_ms = now_ms;
        self.familiar.now_ms = now_ms;
        if let Some((at, _)) = &self.joining
            && now_ms >= *at
        {
            self.joining = None;
            self.familiar.control.wifi_connecting = false;
            self.changed = true;
        }
        if let Some(now) = self.familiar.system.now_playing.as_mut()
            && now.playing
        {
            let length = TRACKS[self.track].2;
            self.played += elapsed / 1000.0;
            now.progress = (self.played / length).min(1.0);
            if self.played >= length {
                self.media(MediaRequest::Next);
            }
        }
        self.familiar.control.bluetooth_device =
            self.familiar.demo.devices(BtState::Connected).first().map(|(_, d)| d.name.clone());
        self.play_along();
        if std::mem::take(&mut self.changed) && self.cut {
            for _ in 0..CUT_STEPS {
                self.familiar.tick_orb(STEP_MS);
            }
        }
        // A spring is only stable in short steps.
        let steps = (dt / 34.0).ceil().max(1.0);
        for _ in 0..steps as usize {
            self.familiar.tick_orb(dt / steps);
        }
        self.familiar.tick_tooltip(dt.min(34.0));
        self.familiar.tick_menu(dt.min(34.0));
        self.run_requests();
        self.watch_agent();
    }

    fn play_along(&mut self) {
        let phase = self.familiar.agent.phase();
        match self.playing {
            Some(Playing::Holding { until }) if self.now_ms >= until => {
                self.familiar.agent.apply(spatil_familiar::agent::AgentEvent::Release);
                self.playing = Some(Playing::Along);
                self.changed = true;
            }
            Some(Playing::Along) if phase == AgentPhase::WaitingForYou || self.plan_open() => {
                self.playing = Some(Playing::Reading { until: self.now_ms + READ_MS });
            }
            Some(Playing::Reading { until }) if self.now_ms >= until => {
                self.playing = None;
                if self.plan_open() {
                    self.act(|f| f.agent_activate(Target::PlanDoIt));
                } else {
                    self.act(|f| f.agent.apply(spatil_familiar::agent::AgentEvent::DoIt));
                }
            }
            Some(Playing::Along) if phase == AgentPhase::Answering => self.playing = None,
            _ => {}
        }
    }

    fn plan_open(&self) -> bool {
        self.familiar.orb_expanded() && self.familiar.card.top() == Panel::AgentPlan
    }

    /// Tells the page when the agent's phase changes or it starts another step.
    fn watch_agent(&mut self) {
        let phase = self.familiar.agent.phase();
        // The answer is the banner's to say, so the card steps out of its way.
        if phase == AgentPhase::Answering && self.familiar.orb_expanded() {
            self.familiar.close_orb();
        }
        // The banner's run counts steps finished, the card's the step under way.
        let step = match phase {
            AgentPhase::Working { step, .. } if self.familiar.card.ask.flow == spatil_familiar::panels::agent::Flow::None => step as usize + 1,
            AgentPhase::Working { step, .. } => step as usize,
            _ => 0,
        };
        let total = if let AgentPhase::Working { total, .. } = phase { total as usize } else { 0 };
        if phase.as_str() != self.phase.as_str() {
            self.events.push(Event::Phase { phase: phase.as_str() });
            self.step = 0;
            self.changed = true;
        }
        self.phase = phase;
        while self.step < step.min(total) {
            self.step += 1;
            self.events.push(Event::Step { step: self.step });
        }
    }

    /// Where something is, for a script: a card target, banner button or the orb, by name.
    pub fn rect_of(&self, name: &str) -> Option<[f32; 4]> {
        let f = &self.familiar;
        match name {
            "orb" => f.orb_rect().map(|r| r.to_f32()),
            "card" => f.card_rect(),
            "banner" => f.banner_rect(),
            "crown" => f.crown_rect(),
            "undo" => f.banner_button(BannerButton::Undo),
            "do_it" => f.banner_button(BannerButton::DoIt).or_else(|| f.card_target_rect(&Target::PlanDoIt)),
            _ => f.card.hits.rect_of(|t| format!("{t:?}") == name),
        }
    }

    pub fn corner(&self) -> Corner {
        self.familiar.orb_corner()
    }

    pub fn set_corner(&mut self, corner: &str) {
        if let Some(corner) = Corner::parse(corner) {
            self.familiar.preview_orb_corner(corner);
            self.changed = true;
        }
    }
}

impl Default for Desk {
    fn default() -> Self {
        Self::new()
    }
}

fn leave_network(f: &mut Familiar) {
    if let Some(left) = f.control.current.take() {
        f.control.networks.insert(0, WifiNetwork { saved: true, ..left });
    }
}

fn now_playing(track: usize, progress: f32) -> NowPlaying {
    let (title, artist, _) = TRACKS[track % TRACKS.len()];
    NowPlaying { title: title.to_string(), artist: artist.to_string(), playing: true, progress }
}

/// Every window on the Map with its group, the lone ones counted past the last group.
fn map_panes(windows: &PageWindows) -> impl Iterator<Item = (usize, &PageWindow)> {
    let lone = windows.groups.len();
    let grouped = windows.groups.iter().enumerate().flat_map(|(g, group)| group.windows.iter().map(move |w| (g, w)));
    grouped.chain(windows.lone.iter().map(move |w| (lone, w)))
}

const DAYS: [&str; 7] = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"];
const MONTHS: [&str; 12] =
    ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];

fn day_name((y, m, d): (i32, u32, u32)) -> &'static str {
    DAYS[widgets::weekday(y, m, d) as usize % 7]
}

fn date_line(date: (i32, u32, u32)) -> String {
    format!("{} {} {}", day_name(date), date.2, MONTHS[(date.1 as usize).clamp(1, 12) - 1])
}

fn days_after((y, m, d): (i32, u32, u32), days: u32) -> (i32, u32, u32) {
    let (mut y, mut m, mut d) = (y, m, d + days);
    while d > widgets::days_in_month(y, m) {
        d -= widgets::days_in_month(y, m);
        (y, m) = widgets::add_months(y, m, 1);
    }
    (y, m, d)
}

/// The sample's events moved to the visitor's today: a call in the next half hour, an evening
/// plan, something tomorrow, and a few dots on the month.
fn agenda(clock: Clock) -> Vec<CalendarEvent> {
    let hm = |minutes: u32| format!("{:02}:{:02}", (minutes / 60) % 24, minutes % 60);
    let now = (clock.seconds / 60.0) as u32;
    let call = (now + 10).div_ceil(15) * 15;
    let event = |date, start: String, end: Option<String>, title: &str| CalendarEvent {
        date,
        start,
        end,
        day_label: None,
        title: title.to_string(),
        detail: None,
        join: false,
        link: None,
    };
    let tomorrow = days_after(clock.date, 1);
    let (y, m, today) = clock.date;
    let mut events: Vec<CalendarEvent> = [3, 10, 19, 24]
        .into_iter()
        .filter(|d| *d != today && *d != tomorrow.2)
        .map(|d| event((y, m, d), String::new(), None, ""))
        .collect();
    if call < 24 * 60 {
        events.push(CalendarEvent {
            detail: Some(format!("In {} min · video call", call - now)),
            join: true,
            ..event(clock.date, hm(call), Some(hm(call + 45)), "Design review")
        });
    }
    if call + 60 < 18 * 60 + 30 {
        events.push(event(clock.date, "18:30".to_string(), Some("19:00".to_string()), "Gym"));
    }
    events.push(CalendarEvent {
        day_label: Some(day_name(tomorrow)[..3].to_string()),
        ..event(tomorrow, String::new(), None, "Spatil 0.3 release")
    });
    events
}

/// The three windows the sample request names, for the page to stand in its scene.
pub fn cast() -> [String; 3] {
    let tags: Vec<String> = sample::Demo::design()
        .plan
        .iter()
        .flatten()
        .filter_map(|part| if let sample::Inline::Tag(t) = part { Some(t.clone()) } else { None })
        .collect();
    tags.try_into().unwrap_or_default()
}

#[cfg(test)]
#[path = "tests/desk.rs"]
mod tests;
