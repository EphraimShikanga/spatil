//! All demo data, copied from the design, and its transitions.

/// Where a panel's data comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Live,
    Demo,
    /// The service is missing (no adapter, no daemon, or its name owned by someone else).
    Absent,
}

/// Logs an action that would reach a backend that does not exist yet.
pub fn log(action: &str) {
    tracing::info!("demo: {action}");
}

use crate::control::{Battery, ControlData, TrayEntry, WifiNetwork};
use spatil_hud::tone::Tone;

// ---- Bluetooth ----

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BtState {
    Connected,
    Paired,
    Nearby,
}

#[derive(Debug, Clone, PartialEq)]
pub struct BtDevice {
    pub name: String,
    /// The design icon: `bt-headphones`, `bt-keyboard`, `bt-speaker`, `bt-phone`.
    pub icon: &'static str,
    pub state: BtState,
    /// "Battery 80% · playing sound" while connected.
    pub connected_detail: String,
}

impl BtDevice {
    pub fn detail(&self) -> &str {
        match self.state {
            BtState::Connected => &self.connected_detail,
            BtState::Paired => "Not connected",
            BtState::Nearby => "Not paired",
        }
    }

    pub fn action(&self) -> &'static str {
        match self.state {
            BtState::Connected => "Disconnect",
            BtState::Paired => "Connect",
            BtState::Nearby => "Pair",
        }
    }
}

// ---- Sound ----

#[derive(Debug, Clone, PartialEq)]
pub struct SoundOutput {
    pub name: String,
    pub icon: &'static str,
}

/// One app in the top-down diagram: its dot and label in the diagram's own 324x112 box.
#[derive(Debug, Clone, PartialEq)]
pub struct SoundApp {
    pub name: String,
    pub volume: f32,
    pub dot: [f32; 2],
    pub radius: f32,
    pub near: bool,
}

// ---- Battery ----

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PowerMode {
    Saver,
    Balanced,
    Performance,
}

impl PowerMode {
    pub const ALL: [Self; 3] = [Self::Saver, Self::Balanced, Self::Performance];

    pub fn label(self) -> &'static str {
        match self {
            Self::Saver => "Saver",
            Self::Balanced => "Balanced",
            Self::Performance => "Performance",
        }
    }

    pub fn icon(self) -> &'static str {
        match self {
            Self::Saver => "mode-saver",
            Self::Balanced => "mode-balanced",
            Self::Performance => "mode-performance",
        }
    }

    /// Balanced is the design's own line.
    pub fn line(self) -> &'static str {
        match self {
            Self::Saver => "Longest battery, slower when busy.",
            Self::Balanced => "Full speed when something needs it, quiet the rest of the time.",
            Self::Performance => "Full speed all the time, uses more power.",
        }
    }
}

// ---- Session ----

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionAction {
    LogOut,
    Restart,
    ShutDown,
}

impl SessionAction {
    pub const ROWS: [Self; 3] = [Self::LogOut, Self::Restart, Self::ShutDown];

    pub fn label(self) -> &'static str {
        match self {
            Self::LogOut => "Log out",
            Self::Restart => "Restart",
            Self::ShutDown => "Shut down",
        }
    }

    pub fn icon(self) -> &'static str {
        match self {
            Self::LogOut => "log-out",
            Self::Restart => "restart",
            Self::ShutDown => "shut-down",
        }
    }
}

// ---- Capture ----

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaptureKind {
    Screenshot,
    Recording,
}

impl CaptureKind {
    pub fn primary(self) -> &'static str {
        match self {
            Self::Screenshot => "Take screenshot",
            Self::Recording => "Start recording",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaptureTarget {
    Window,
    Area,
    Workspace,
    View,
}

impl CaptureTarget {
    pub const ALL: [Self; 4] = [Self::Window, Self::Area, Self::Workspace, Self::View];
    pub const TO_RECORD: [Self; 3] = [Self::Window, Self::Area, Self::View];

    pub fn label(self) -> &'static str {
        match self {
            Self::Window => "A window",
            Self::Area => "An area",
            Self::Workspace => "A workspace",
            Self::View => "The whole view",
        }
    }

    /// What it is remembered by.
    pub fn key(self) -> &'static str {
        match self {
            Self::Window => "window",
            Self::Area => "area",
            Self::Workspace => "workspace",
            Self::View => "view",
        }
    }
}

pub const DELAYS: [&str; 4] = ["None", "3 seconds", "5 seconds", "10 seconds"];
pub(crate) const DELAYS_S: [u32; 4] = [0, 3, 5, 10];

/// What a recording hears.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sound {
    None,
    Computer,
    Microphone,
    Both,
}

impl Sound {
    pub const ALL: [Self; 4] = [Self::None, Self::Computer, Self::Microphone, Self::Both];

    pub fn label(self) -> &'static str {
        match self {
            Self::None => "None",
            Self::Computer => "Computer",
            Self::Microphone => "Microphone",
            Self::Both => "Both",
        }
    }

    /// What it is remembered by.
    pub fn key(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Computer => "computer",
            Self::Microphone => "microphone",
            Self::Both => "both",
        }
    }

    pub fn microphone(self) -> bool {
        matches!(self, Self::Microphone | Self::Both)
    }

    pub fn computer(self) -> bool {
        matches!(self, Self::Computer | Self::Both)
    }

    pub fn without_microphone(self) -> Self {
        if self.computer() { Self::Computer } else { Self::None }
    }

    pub fn without_computer(self) -> Self {
        if self.microphone() { Self::Microphone } else { Self::None }
    }

    pub fn with_microphone(self) -> Self {
        if self.computer() { Self::Both } else { Self::Microphone }
    }

    pub fn with_computer(self) -> Self {
        if self.microphone() { Self::Both } else { Self::Computer }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Capture {
    pub kind: CaptureKind,
    pub target: CaptureTarget,
    pub delay: usize,
    pub cursor: bool,
    pub clipboard: bool,
    pub video: Video,
}

/// The panel's side for recordings.
#[derive(Debug, Clone, PartialEq)]
pub struct Video {
    pub target: CaptureTarget,
    pub delay: usize,
    pub cursor: bool,
    pub sound: Sound,
    /// The processor makes the videos here, as far as the last one showed.
    pub by_processor: bool,
}

impl Default for Video {
    fn default() -> Self {
        Self { target: CaptureTarget::View, delay: 0, cursor: true, sound: Sound::Computer, by_processor: false }
    }
}

impl Default for Capture {
    fn default() -> Self {
        Self { kind: CaptureKind::Screenshot, target: CaptureTarget::Window, delay: 0, cursor: false, clipboard: true, video: Video::default() }
    }
}

// ---- Privacy ----

#[derive(Debug, Clone, PartialEq)]
pub struct PrivacyRow {
    /// What the app does, after its name: "hears you".
    pub does: &'static str,
    pub app: String,
    pub icon: &'static str,
    /// The camera has no safe stop, so its row has no button.
    pub stoppable: bool,
    /// It listens to a microphone that is off.
    pub silenced: bool,
}

// ---- Alerts ----

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Alert {
    /// The notification server's id; 0 for demo cards.
    pub id: u32,
    pub app: String,
    pub icon: &'static str,
    /// An uploaded app icon drawn in the chip in place of `icon`.
    pub pixmap: Option<String>,
    pub when: String,
    pub title: String,
    pub body: String,
    pub actions: Vec<String>,
    pub unread: bool,
    /// Same-app notifications behind this one; drawn as depth slivers until expanded.
    pub stacked: Vec<Alert>,
    /// What the arrival banner shows of the body, when the design writes it out.
    pub preview: Option<String>,
    /// A click on its banner acts on it, instead of showing Alerts.
    pub opens: bool,
    /// The body as weight and italic runs, already fitted to two lines; empty draws `body`.
    pub markup: Vec<crate::markup::Span>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct EarlierAlert {
    pub icon: &'static str,
    pub pixmap: Option<String>,
    pub text: String,
    pub when: String,
}

// ---- Calendar ----

#[derive(Debug, Clone, PartialEq)]
pub struct CalendarEvent {
    /// (year, month 1-12, day)
    pub date: (i32, u32, u32),
    pub start: String,
    pub end: Option<String>,
    /// What the list shows in place of the time when the event is not today ("Sat").
    pub day_label: Option<String>,
    pub title: String,
    pub detail: Option<String>,
    pub join: bool,
    /// What Join opens (live events only).
    pub link: Option<String>,
}

// ---- Windows ----

#[derive(Debug, Clone, PartialEq)]
pub struct DemoWindow {
    pub app: String,
    pub title: String,
    /// `rotateY` in degrees, as the design poses the thumbnail.
    pub yaw: f32,
    pub focused: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct WindowGroup {
    pub name: String,
    pub where_: String,
    /// The arrow icon before `where_`, when the group is not in front.
    pub arrow: Option<&'static str>,
    pub windows: Vec<DemoWindow>,
    /// "Firefox · PDF reader": the further group's apps line.
    pub apps: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LoneWindow {
    pub app: String,
    pub title: String,
    pub direction: String,
    pub arrow: &'static str,
}

// ---- Map ----

#[derive(Debug, Clone, PartialEq)]
pub struct MapView {
    pub name: String,
}

/// A window standing on the Map's floor: its foot at `at` in the 300x300 floor,
/// turned `turn` degrees about it, `size` wide and tall.
#[derive(Debug, Clone, PartialEq)]
pub struct MapWindow {
    pub group: String,
    pub at: [f32; 2],
    pub turn: f32,
    pub size: [f32; 2],
    pub color: Tone,
    pub focused: bool,
}

// ---- Agent ----

#[derive(Debug, Clone, PartialEq)]
pub enum Inline {
    Text(String),
    Strong(String),
    Tag(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Suggestion {
    pub icon: &'static str,
    pub text: String,
}

/// The Level design's second lines and layout, for the fixture.
#[derive(Debug, Clone, PartialEq)]
pub struct LevelSample {
    pub speakers: String,
    pub display: String,
    pub layout_name: String,
    pub layout_code: String,
}

// ---- Everything ----

#[derive(Debug, Clone, PartialEq)]
pub struct Demo {
    pub bluetooth: Vec<BtDevice>,
    pub outputs: Vec<SoundOutput>,
    pub output: usize,
    pub spatial: bool,
    pub apps: Vec<SoundApp>,
    pub input: String,
    pub level: LevelSample,
    pub battery_left: String,
    pub battery_detail: String,
    pub power_mode: PowerMode,
    /// The session row whose confirmation is open.
    pub confirm: Option<SessionAction>,
    pub privacy: Vec<PrivacyRow>,
    pub alerts: Vec<Alert>,
    pub earlier: Vec<EarlierAlert>,
    /// Arrivals the `demo_alert` IPC fires, in turn.
    pub arrivals: Vec<Alert>,
    pub next_arrival: usize,
    pub today: (i32, u32, u32),
    pub events: Vec<CalendarEvent>,
    pub groups: Vec<WindowGroup>,
    pub lone: Vec<LoneWindow>,
    pub views: Vec<MapView>,
    pub view: usize,
    pub map_windows: Vec<MapWindow>,
    pub readout: [(String, String); 3],
    pub suggestions: Vec<Suggestion>,
    pub request: String,
    pub plan: Vec<Vec<Inline>>,
    pub run: Vec<Vec<Inline>>,
    pub run_pending: Vec<String>,
    pub voice_transcript: String,
    pub displays: crate::system::Displays,
}

/// The design's two screens: the laptop on the left with the orb, the HP on its right, chosen.
/// The panel's size is the one that draws the design's 88x50 slab beside the HP's 92x52.
fn displays() -> crate::system::Displays {
    use crate::system::Screen;
    crate::system::Displays {
        screens: vec![
            Screen {
                name: s("eDP-1"),
                label: s("Built-in"),
                rect: [0, 84, 1836, 1044],
                mode: s("1836 × 1044 · 60 Hz"),
                brightness: Some(0.8),
                scale: 1.0,
                orb: true,
            },
            Screen {
                name: s("DP-1"),
                label: s("HP E243m"),
                rect: [1836, 0, 1920, 1080],
                mode: s("1920 × 1080 · 60 Hz"),
                brightness: Some(0.6),
                scale: 1.0,
                orb: false,
            },
        ],
        selected: 1,
        model: spatil_config::OutputModel::Continuous,
    }
}

fn s(v: &str) -> String {
    v.to_string()
}

/// The Overview's sample data.
pub fn control() -> ControlData {
    let net = |ssid: &str, strength: u8, secured: bool, freq: u32| WifiNetwork {
        ssid: ssid.to_string(),
        strength,
        secured,
        enterprise: false,
        frequency_mhz: freq,
        saved: false,
    };
    ControlData {
        wifi_available: true,
        wifi_on: true,
        wifi_blocked: false,
        wifi_connecting: false,
        current: Some(WifiNetwork { saved: true, ..net("Harbour", 55, true, 5180) }),
        networks: vec![
            net("Rooftop", 82, true, 2437),
            net("HomeNet-5G", 61, true, 5240),
            net("Office-Guest", 41, false, 2412),
            net("Mifi-2A7C", 18, true, 2462),
        ],
        bluetooth_on: true,
        bluetooth_blocked: false,
        bluetooth_device: Some("Headphones".to_string()),
        battery: Some(Battery { percent: 72, seconds: Some(4 * 3600 + 10 * 60) }),
        volume: 0.74,
        muted: false,
        mic_muted: false,
        output: "Speakers".to_string(),
        brightness: Some(0.60),
        display: "Built-in".to_string(),
        tray: ["dest:fixture:cloud", "dest:fixture:chat", "dest:fixture:shield"]
            .into_iter()
            .map(|key| TrayEntry { key: key.to_string(), module: None })
            .collect(),
        date: "Friday 27 November".to_string(),
    }
}

impl Demo {
    pub fn design() -> Self {
        let bt = |name: &str, icon, state, detail: &str| BtDevice { name: s(name), icon, state, connected_detail: s(detail) };
        let alert = |app: &str, icon, when: &str, title: &str, body: &str, actions: &[&str], unread| Alert {
            id: 0,
            app: s(app),
            icon,
            pixmap: None,
            when: s(when),
            title: s(title),
            body: s(body),
            actions: actions.iter().map(|a| s(a)).collect(),
            unread,
            stacked: Vec::new(),
            preview: None,
            opens: false,
            markup: Vec::new(),
        };
        let downloads = Alert {
            // Asked: the hidden two are Downloads cards with only the app and the time.
            stacked: vec![
                alert("Downloads", "alert-download", "12 min", "", "", &[], false),
                alert("Downloads", "alert-download", "12 min", "", "", &[], false),
            ],
            ..alert("Downloads", "alert-download", "12 min", "spatil-0.3.tar.gz finished", "and 2 more", &[], false)
        };
        let t = |v: &str| Inline::Text(s(v));
        let b = |v: &str| Inline::Strong(s(v));
        let tag = |v: &str| Inline::Tag(s(v));
        let mut demo = Self {
            bluetooth: vec![
                bt("Headphones", "bt-headphones", BtState::Connected, "Battery 80% · playing sound"),
                bt("Keyboard", "bt-keyboard", BtState::Connected, "Battery 45%"),
                bt("Kitchen speaker", "bt-speaker", BtState::Paired, "Connected"),
                bt("Phone", "bt-phone", BtState::Nearby, "Connected"),
            ],
            outputs: vec![
                SoundOutput { name: s("Speakers"), icon: "out-speakers" },
                SoundOutput { name: s("Headphones"), icon: "out-headphones" },
                SoundOutput { name: s("Monitor (HDMI)"), icon: "out-monitor" },
            ],
            output: 0,
            spatial: true,
            apps: vec![
                SoundApp { name: s("Firefox"), volume: 0.8, dot: [112.0, 66.0], radius: 6.0, near: true },
                SoundApp { name: s("Music"), volume: 0.6, dot: [238.0, 26.0], radius: 4.0, near: false },
            ],
            input: s("Built-in microphone"),
            level: LevelSample {
                speakers: s("Built-in speakers"),
                display: s("Built-in display"),
                layout_name: s("French (AZERTY)"),
                layout_code: s("FR"),
            },
            battery_left: s("4 h 10 min left"),
            battery_detail: s("On battery · health 94%"),
            power_mode: PowerMode::Balanced,
            confirm: Some(SessionAction::ShutDown),
            privacy: vec![
                PrivacyRow { does: "hears you", app: s("Discord"), icon: "privacy-mic", stoppable: true, silenced: false },
                PrivacyRow { does: "sees your screen", app: s("Firefox"), icon: "privacy-screen", stoppable: true, silenced: false },
            ],
            alerts: vec![
                alert(
                    "System",
                    "alert-system",
                    "now",
                    "Updates are ready",
                    "Restart to finish installing 14 updates. Your windows will be where you left them.",
                    &["Restart", "Tonight"],
                    true,
                ),
                alert("Messages", "alert-message", "4 min", "Wanjiru", "Pushed the fix. Can you try it on the laptop before lunch?", &[], true),
                downloads,
            ],
            earlier: vec![
                EarlierAlert { icon: "earlier-calendar", pixmap: None, text: s("Design review moved to 15:00"), when: s("09:12") },
                EarlierAlert { icon: "earlier-battery", pixmap: None, text: s("Fully charged. You can unplug."), when: s("07:40") },
            ],
            arrivals: Vec::new(),
            next_arrival: 0,
            today: (2026, 11, 27),
            events: {
                let ev = |d: u32, start: &str, end: Option<&str>, day: Option<&str>, title: &str, detail: Option<&str>, join| CalendarEvent {
                    date: (2026, 11, d),
                    start: s(start),
                    end: end.map(s),
                    day_label: day.map(s),
                    title: s(title),
                    detail: detail.map(s),
                    join,
                    link: None,
                };
                vec![
                    ev(3, "", None, None, "", None, false),
                    ev(10, "", None, None, "", None, false),
                    ev(19, "", None, None, "", None, false),
                    ev(24, "", None, None, "", None, false),
                    ev(27, "15:00", Some("15:45"), None, "Design review", Some("In 28 min · video call"), true),
                    ev(27, "18:30", Some("19:00"), None, "Gym", None, false),
                    ev(28, "", None, Some("Sat"), "Spatil 0.3 release", None, false),
                    CalendarEvent { date: (2026, 12, 2), ..ev(2, "", None, None, "", None, false) },
                ]
            },
            groups: vec![
                WindowGroup {
                    name: s("Workbench"),
                    where_: s("In front of you"),
                    arrow: None,
                    windows: vec![
                        DemoWindow { app: s("kitty"), title: s("~/spatil"), yaw: 14.0, focused: true },
                        DemoWindow { app: s("Code"), title: s("orb.wgsl"), yaw: 0.0, focused: false },
                        DemoWindow { app: s("Firefox"), title: s("Smithay docs"), yaw: -14.0, focused: false },
                    ],
                    apps: String::new(),
                },
                WindowGroup {
                    name: s("Reading"),
                    where_: s("Behind you"),
                    arrow: Some("arrow-down"),
                    windows: vec![
                        DemoWindow { app: s("Firefox"), title: s("PDF reader"), yaw: 0.0, focused: false },
                        DemoWindow { app: s("Firefox"), title: s("PDF reader"), yaw: 0.0, focused: false },
                    ],
                    apps: s("Firefox · PDF reader"),
                },
            ],
            lone: vec![
                LoneWindow { app: s("Music"), title: s("Focus playlist"), direction: s("Left"), arrow: "arrow-left" },
                LoneWindow { app: s("Mail"), title: s("Inbox"), direction: s("Far right"), arrow: "arrow-right" },
            ],
            views: vec![MapView { name: s("Workbench") }, MapView { name: s("Reading") }],
            view: 0,
            map_windows: {
                let w = |group: &str, at: [f32; 2], turn: f32, size: [f32; 2], color, focused| MapWindow {
                    group: s(group),
                    at,
                    turn,
                    size,
                    color,
                    focused,
                };
                vec![
                    w("Workbench", [110.0, 64.0], -18.0, [44.0, 30.0], Tone::ArtHere, true),
                    w("Workbench", [156.0, 52.0], 0.0, [48.0, 32.0], Tone::ArtNear, false),
                    w("Workbench", [206.0, 66.0], 18.0, [44.0, 30.0], Tone::ArtNear, false),
                    w("Reading", [132.0, 262.0], 180.0, [34.0, 24.0], Tone::ArtFar, false),
                    w("Reading", [172.0, 262.0], 180.0, [34.0, 24.0], Tone::ArtFar, false),
                    w("Music", [30.0, 150.0], -90.0, [38.0, 26.0], Tone::ArtFar, false),
                    w("Mail", [262.0, 110.0], 70.0, [38.0, 26.0], Tone::ArtFar, false),
                ]
            },
            readout: [(s("CPU"), s("12%")), (s("Memory"), s("5.1 / 16 GB")), (s("Heat"), s("48 °C"))],
            suggestions: vec![
                Suggestion { icon: "suggest-group", text: s("Group what I'm working on and put it in front of me") },
                Suggestion { icon: "suggest-back", text: s("Send everything I haven't touched today further back") },
                Suggestion { icon: "suggest-morning", text: s("Set up my morning: mail, calendar and the news, side by side") },
            ],
            request: s("Group my terminal and browser into a research cluster, push it back, and bring my editor to me."),
            plan: vec![
                vec![t("Group "), tag("kitty"), t(" and "), tag("Firefox"), t(" into a new constellation, "), b("Research")],
                vec![t("Push "), b("Research"), t(" two layers back")],
                vec![t("Bring "), tag("Code — orb.wgsl"), t(" in front of you")],
            ],
            run: vec![
                vec![t("Grouped kitty and Firefox into "), b("Research")],
                vec![t("Pushing Research two layers back")],
                vec![t("Bring Code in front of you")],
            ],
            run_pending: Vec::new(),
            voice_transcript: s("bring my editor in front of me"),
            displays: displays(),
        };
        // Arrival's banner is the Messages card, its body cut short; the
        // others follow in turn.
        demo.arrivals = [1, 0, 2].iter().map(|&i| Alert { stacked: Vec::new(), ..demo.alerts[i].clone() }).collect();
        demo.arrivals[0].preview = Some(s("Pushed the fix. Can you try it…"));
        demo
    }

    // ---- Transitions ----

    /// Disconnect → Paired, Connect → Connected, Pair → Paired. Order within a group is kept.
    pub fn bluetooth_action(&mut self, index: usize) {
        let Some(device) = self.bluetooth.get_mut(index) else { return };
        let (to, verb) = match device.state {
            BtState::Connected => (BtState::Paired, "disconnect"),
            BtState::Paired => (BtState::Connected, "connect"),
            BtState::Nearby => (BtState::Paired, "pair"),
        };
        log(&format!("bluetooth {verb} {}", device.name));
        device.state = to;
    }

    pub fn devices(&self, state: BtState) -> Vec<(usize, &BtDevice)> {
        self.bluetooth.iter().enumerate().filter(|(_, d)| d.state == state).collect()
    }

    /// Confirms the open session row: returns it and closes the confirmation. Only logs.
    pub fn session_confirm(&mut self) -> Option<SessionAction> {
        self.confirm.take()
    }

    /// Clear all removes the cards above "Earlier".
    pub fn clear_alerts(&mut self) {
        log("clear all notifications");
        self.alerts.clear();
    }

    /// An action button logs and dismisses its card.
    pub fn alert_action(&mut self, index: usize, action: usize) {
        if let Some(alert) = self.alerts.get(index) {
            log(&format!("{} {}", alert.app.to_lowercase(), alert.actions.get(action).map_or("", |a| a.as_str()).to_lowercase()));
            self.alerts.remove(index);
        }
    }

    /// A stack expands in place into its cards.
    pub fn expand_stack(&mut self, index: usize) {
        let Some(alert) = self.alerts.get_mut(index) else { return };
        let rest = std::mem::take(&mut alert.stacked);
        if alert.body.starts_with("and ") {
            alert.body.clear();
        }
        let at = index + 1;
        for (i, a) in rest.into_iter().enumerate() {
            self.alerts.insert(at + i, a);
        }
    }

    /// Stop removes a privacy row; true when none are left.
    pub fn stop_privacy(&mut self, index: usize) -> bool {
        if index < self.privacy.len() {
            let row = self.privacy.remove(index);
            log(&format!("stop: {} {}", row.app, row.does));
        }
        self.privacy.is_empty()
    }

    /// The next arrival, round robin.
    pub fn take_arrival(&mut self) -> Option<Alert> {
        if self.arrivals.is_empty() {
            return None;
        }
        let alert = self.arrivals[self.next_arrival % self.arrivals.len()].clone();
        self.next_arrival += 1;
        Some(alert)
    }

    pub fn has_events_on(&self, date: (i32, u32, u32)) -> bool {
        self.events.iter().any(|e| e.date == date)
    }

    pub fn on_day(&self, date: (i32, u32, u32)) -> Vec<CalendarEvent> {
        self.events.iter().filter(|e| e.date == date && !e.title.is_empty()).cloned().collect()
    }

    /// The events listed under the month: today's timed ones, then the next day's.
    pub fn upcoming(&self) -> Vec<&CalendarEvent> {
        self.events.iter().filter(|e| !e.title.is_empty()).collect()
    }
}

#[cfg(test)]
#[path = "tests/sample.rs"]
mod tests;
