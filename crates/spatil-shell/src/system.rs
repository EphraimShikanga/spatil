//! The system as the shell shows it: plain data, filled by whoever hosts it.

use crate::card::Panel;
use crate::control::WifiNetwork;
use crate::sample::{Alert, BtState, CalendarEvent, EarlierAlert, PrivacyRow, SessionAction, SoundOutput, Source};

/// Where each panel's data comes from; the panels without a backend are always Demo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sources {
    pub displays: Source,
    pub wifi: Source,
    pub bluetooth: Source,
    pub sound: Source,
    pub battery: Source,
    pub calendar: Source,
    pub session: Source,
    pub alerts: Source,
    pub capture: Source,
}

impl Sources {
    pub const DEMO: Self = Self {
        displays: Source::Demo,
        wifi: Source::Demo,
        bluetooth: Source::Demo,
        sound: Source::Demo,
        battery: Source::Demo,
        calendar: Source::Demo,
        session: Source::Demo,
        alerts: Source::Demo,
        capture: Source::Demo,
    };

    pub fn of(&self, panel: Panel) -> Source {
        match panel {
            Panel::Displays => self.displays,
            Panel::Wifi => self.wifi,
            Panel::Bluetooth => self.bluetooth,
            Panel::Sound => self.sound,
            Panel::Battery => self.battery,
            Panel::Calendar => self.calendar,
            Panel::Session => self.session,
            Panel::Alerts => self.alerts,
            Panel::Capture => self.capture,
            _ => Source::Demo,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct BtRow {
    /// What a click names the device by.
    pub id: String,
    pub group: BtState,
    pub name: String,
    pub icon: &'static str,
    pub connected: bool,
    pub detail: String,
    pub action: &'static str,
    pub enabled: bool,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Bluetooth {
    pub devices: Vec<BtRow>,
    pub searching: bool,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Sound {
    pub outputs: Vec<SoundOutput>,
    pub chosen: Option<usize>,
    /// Each app's name and volume.
    pub apps: Vec<(String, f32)>,
    pub input: Option<String>,
}

/// What Level's strip says about each kind.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Levels {
    pub volume: f32,
    pub muted: bool,
    pub speakers: String,
    pub brightness: f32,
    pub display: String,
    pub mic_muted: bool,
    pub mic: String,
    /// The keyboard layout's name and short code.
    pub layout: (String, String),
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Power {
    pub headline: String,
    pub detail: String,
    /// The chosen mode and which answer; none without a power-profiles daemon.
    pub modes: Option<(Option<usize>, [bool; 3])>,
    /// What the system does by itself when the battery is empty.
    pub when_empty: Option<WhenEmpty>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WhenEmpty {
    TurnsOff,
    Sleeps,
}

/// Which session actions the system allows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Gates {
    pub sleep: bool,
    pub log_out: bool,
    pub restart: bool,
    pub shut_down: bool,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Session {
    pub gates: Option<Gates>,
    /// The confirm row's running-command sentence.
    pub running: Option<String>,
}

pub type Date = (i32, u32, u32);

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Calendar {
    pub today: Date,
    pub events: Vec<CalendarEvent>,
    /// What is on the day that was picked.
    pub picked: Option<(Date, Vec<CalendarEvent>)>,
    /// The days of the month on show that have events.
    pub marked: Vec<Date>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Alerts {
    pub cards: Vec<Alert>,
    pub earlier: Vec<EarlierAlert>,
    pub absent: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct NowPlaying {
    pub title: String,
    pub artist: String,
    pub playing: bool,
    /// 0..1 of the track.
    pub progress: f32,
    /// How long the whole track takes at the speed it plays, in ms; 0 when unknown.
    pub lasts_ms: f32,
}

/// One enabled monitor, as the Displays panel draws it.
#[derive(Debug, Clone, PartialEq)]
pub struct Screen {
    /// The connector, what a request names it by.
    pub name: String,
    /// "Built-in" for the laptop's panel, else the model.
    pub label: String,
    /// Its place and size in the layout, logical px.
    pub rect: [i32; 4],
    /// "1920 × 1080 · 60 Hz".
    pub mode: String,
    /// None when nothing can set it (a monitor that doesn't answer DDC).
    pub brightness: Option<f32>,
    pub scale: f64,
    /// The orb is on this one.
    pub orb: bool,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Displays {
    pub screens: Vec<Screen>,
    /// Shown first: the screen the orb is on.
    pub selected: usize,
    pub model: spatil_config::OutputModel,
}

/// What the Displays panel asks of its host, each naming a screen by its connector.
#[derive(Debug, Clone, PartialEq)]
pub enum DisplayRequest {
    Move(String, [i32; 2]),
    Brightness(String, f32),
    Scale(String, f64),
    Orb(String),
    Model(spatil_config::OutputModel),
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct System {
    pub displays: Displays,
    pub bluetooth: Bluetooth,
    pub sound: Sound,
    pub levels: Levels,
    pub power: Power,
    pub session: Session,
    pub calendar: Calendar,
    pub alerts: Alerts,
    pub privacy: Vec<PrivacyRow>,
    pub now_playing: Option<NowPlaying>,
}

/// What the Session panel and IPC `session` can ask for.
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
}

/// Whether the gates allow a command; Lock always works.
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

#[derive(Debug, Clone, PartialEq)]
pub enum WifiRequest {
    Power(bool),
    Disconnect,
    Saved(WifiNetwork),
    Join { network: WifiNetwork, password: Option<String> },
}

#[derive(Debug, Clone, PartialEq)]
pub enum AlertRequest {
    ClearAll,
    /// Card and button, as last drawn.
    Action(usize, usize),
    Body(usize),
    Expand(usize),
    /// It goes away unread, and what is stacked under it too.
    Clear(usize),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum MediaRequest {
    PlayPause,
    Next,
    Volume(f64),
}

/// What an action on the sample data would have done, for a host that can show it.
#[derive(Debug, Clone, PartialEq)]
pub enum Sampled {
    /// "lock the screen", after "On your desk, this would".
    Would(String),
    /// Fly to a window: its group in the Windows panel, and its place in it.
    Window(usize, usize),
    Group(usize),
    Lone(usize),
    SpreadOut,
    /// A window standing on the Map, by its index.
    MapWindow(usize),
    MapView(usize),
    SaveView,
}

/// What the shell asks its host to do.
#[derive(Debug, Clone, PartialEq)]
pub enum Request {
    CardOpened,
    PanelOpened(Panel),
    Wifi(WifiRequest),
    BluetoothPower(bool),
    /// The device's action button, by `BtRow::id`.
    BluetoothDevice(String),
    Volume(f32),
    /// As the volume keys do it: true is louder.
    StepVolume(bool),
    Muted(bool),
    MicMuted(bool),
    Brightness(f32),
    Display(DisplayRequest),
    AppVolume(usize, f32),
    SoundOutput(usize),
    /// A tray icon pressed by key: its own action, or its menu.
    TrayPressed { id: crate::module::ModuleId, menu: bool },
    PowerMode(usize),
    /// A confirm row opened: read what is still running.
    ReadRunning,
    Session(SessionCommand),
    Alerts(AlertRequest),
    /// The banner of this notification was clicked, and it opens something.
    AlertOpened(u32),
    Media(MediaRequest),
    OpenLink(String),
    /// Take the picture the Capture panel is set to.
    Capture,
    SaveCapture,
    /// Record what the panel's other side is set to.
    Record,
    StopRecording,
    /// Open the panel on that side, for the keys.
    OpenRecording,
    PrivacyStop(usize),
    PrivacyFly(usize),
    /// Nobody sees your screen any more.
    StopSharing,
    /// The system's own settings for a module.
    Launch(crate::module::ModuleId),
    /// The battery's warning goes under Alerts, or is no longer true.
    BatteryNotice(Option<[String; 2]>),
    Settings,
    KeepAwake(bool),
    NightLight(bool),
    ToggleScene,
    SaveCorner(spatil_config::Corner),
    /// A line of a workspace's menu. It stays open: the answer may be another question.
    WorkspaceMenu(i32),
    /// Open the drawer: the host knows whether it may, and on which monitor.
    AppDrawer,
    /// An app was picked in the drawer. `icon` is where it was on the screen.
    OpenApp { id: String, shelf: crate::drawer::Shelf, icon: Option<[f32; 4]> },
    /// An open window was picked in the drawer, by its number.
    GoToWindow(u32),
    GoToWorkspace(u32),
    /// Open the control centre on this panel.
    OpenPanel(Panel),
    /// The pinned apps changed.
    Pins(Vec<String>),
    MenuEvent { bus: String, path: String, id: i32 },
    /// The answer's Undo button.
    AgentUndo,
    Sampled(Sampled),
}

#[cfg(test)]
#[path = "tests/system.rs"]
mod tests;
