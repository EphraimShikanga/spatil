//! What the drawer's box finds, and what each row of it says.

use spatil_find::{Entry, Kind, Question, Shelf};

use crate::card::Panel;
use crate::drawer::DrawerApp;
use crate::sample::Source;
use crate::system::Sources;
use crate::timer::{TimerRow, TimerRuntime};

/// The names `[search] finds` has for each kind.
pub(crate) const KINDS: [(&str, Kind); 4] =
    [("windows", Kind::Window), ("apps", Kind::App), ("workspaces", Kind::Workspace), ("panels", Kind::Panel)];
/// More rows than anyone goes through.
const MOST: usize = 100;

/// What a row leads to.
#[derive(Debug, Clone, PartialEq)]
pub enum Target {
    /// By id.
    App(String),
    Window(u32),
    /// By number.
    Workspace(u32),
    Panel(Panel),
    /// The Capture panel's side for recordings.
    Record,
    /// While one runs.
    StopRecording,
    /// While somebody sees your screen.
    StopSharing,
    Timer(TimerRow),
}

/// For tests.
pub(crate) fn name_of(target: &Target) -> String {
    match target {
        Target::App(id) => format!("app:{id}"),
        Target::Window(id) => format!("window:{id}"),
        Target::Workspace(number) => format!("workspace:{number}"),
        Target::Panel(panel) => format!("panel:{panel:?}"),
        Target::Record => "record".to_string(),
        Target::StopRecording => "stop_recording".to_string(),
        Target::StopSharing => "stop_sharing".to_string(),
        Target::Timer(_) => "timer".to_string(),
    }
}

/// An open window as the drawer shows it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct DrawerWindow {
    pub id: u32,
    pub title: String,
    /// The app it belongs to, by its id in the drawer, and what a person calls that.
    pub app: Option<String>,
    pub app_name: String,
    pub workspace: Option<String>,
    /// When you were last in it, in milliseconds since 1970.
    pub used: Option<u64>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct DrawerWorkspace {
    pub number: u32,
    pub name: String,
    pub windows: usize,
}

/// A panel of the control centre: its name, its icon, and the other words for it.
struct PanelWords(Panel, &'static str, &'static str, &'static [&'static str]);

const PANELS: [PanelWords; 9] = [
    PanelWords(Panel::Wifi, "Wi-Fi", "wifi", &["wifi", "network", "internet", "wireless", "connection"]),
    PanelWords(Panel::Bluetooth, "Bluetooth", "bluetooth", &["headphones", "devices", "pair", "wireless"]),
    PanelWords(Panel::Sound, "Sound", "volume", &["volume", "audio", "speakers", "microphone", "output"]),
    PanelWords(Panel::Battery, "Battery", "battery", &["power", "charge", "energy", "saver", "performance"]),
    PanelWords(Panel::Displays, "Displays", "nav-displays", &["monitor", "screen", "brightness", "resolution", "scale"]),
    PanelWords(Panel::Calendar, "Calendar", "calendar", &["date", "events", "meetings", "month"]),
    PanelWords(Panel::Capture, "Capture", "capture", &["screenshot", "picture", "screen", "photo", "print screen", "snapshot"]),
    PanelWords(Panel::Alerts, "Alerts", "alerts", &["notifications", "messages"]),
    PanelWords(Panel::Session, "Power", "power", &["shut down", "restart", "reboot", "log out", "sleep", "suspend", "lock"]),
];

const STOP_SHARING: &str = "Stop sharing";
const RECORD: &str = "Record the screen";
const STOP_RECORDING: &str = "Stop recording";
/// On every line about somebody who sees your screen.
pub const SCREEN_ICON: &str = "privacy-screen";

fn words_of(panel: Panel) -> Option<&'static PanelWords> {
    PANELS.iter().find(|words| words.0 == panel)
}

/// Where a row's picture comes from.
pub(crate) enum Picture<'a> {
    /// An app's icon by its id, or the first letter of the name until there is one.
    App(Option<&'a str>, &'a str),
    Icon(&'static str),
}

/// A row of what was found.
pub(crate) struct Row<'a> {
    pub picture: Picture<'a>,
    pub name: String,
    /// What Enter does.
    pub does: String,
    pub kind: String,
}

/// What there is to stop, and what depends on the computer.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Now {
    pub sharing: bool,
    pub recording: bool,
    /// What the panel with the battery and the power modes is called; None: there is neither.
    pub power: Option<&'static str>,
}

#[derive(Default)]
pub(crate) struct Finds {
    windows: Vec<DrawerWindow>,
    workspaces: Vec<DrawerWorkspace>,
    panels: Vec<Panel>,
    now: Now,
    /// How much each app was picked, by id.
    habits: Vec<(String, f32)>,
    apps_shelf: Shelf<Target>,
    windows_shelf: Shelf<Target>,
    places_shelf: Shelf<Target>,
}

impl Finds {
    fn weight(&self, app: Option<&str>) -> f32 {
        self.habits.iter().find(|(id, _)| Some(id.as_str()) == app).map_or(0.0, |(_, weight)| *weight)
    }

    pub fn put_apps(&mut self, apps: &[DrawerApp]) {
        self.apps_shelf.clear();
        for app in apps {
            let words = std::iter::once(&app.kind).chain(&app.keywords).filter(|word| !word.is_empty()).cloned();
            let entry = Entry {
                kind: Kind::App,
                names: vec![app.name.clone()],
                words: words.collect(),
                app: Some(app.id.clone()),
                at: None,
                weight: self.weight(Some(&app.id)),
            };
            self.apps_shelf.add(Target::App(app.id.clone()), &entry);
        }
    }

    pub fn put_habits(&mut self, habits: Vec<(String, f32)>, apps: &[DrawerApp]) {
        self.habits = habits;
        self.put_apps(apps);
        self.write_windows();
    }

    fn write_windows(&mut self) {
        self.windows_shelf.clear();
        for window in &self.windows {
            let entry = Entry {
                kind: Kind::Window,
                names: vec![window.title.clone(), window.app_name.clone()],
                words: Vec::new(),
                app: window.app.clone(),
                at: window.used,
                weight: self.weight(window.app.as_deref()),
            };
            self.windows_shelf.add(Target::Window(window.id), &entry);
        }
    }

    fn panel_name(&self, panel: Panel, name: &'static str) -> &'static str {
        self.now.power.filter(|_| panel == Panel::Battery).unwrap_or(name)
    }

    /// False if nothing changed.
    pub fn put_open(&mut self, windows: Vec<DrawerWindow>, workspaces: Vec<DrawerWorkspace>, sources: &Sources, now: Now) -> bool {
        let panels: Vec<Panel> = PANELS.iter().map(|words| words.0).filter(|panel| match panel {
            Panel::Battery => now.power.is_some(),
            _ => sources.of(*panel) == Source::Live,
        }).collect();
        if (&windows, &workspaces, &panels, now) == (&self.windows, &self.workspaces, &self.panels, self.now) {
            return false;
        }
        (self.windows, self.workspaces, self.panels, self.now) = (windows, workspaces, panels, now);
        self.write_windows();
        self.places_shelf.clear();
        let entry = |kind: Kind, name: &str, words: &[&str]| Entry {
            kind,
            names: vec![name.to_string()],
            words: words.iter().map(|word| word.to_string()).collect(),
            app: None,
            at: None,
            weight: 0.0,
        };
        for workspace in &self.workspaces {
            self.places_shelf.add(Target::Workspace(workspace.number), &entry(Kind::Workspace, &workspace.name, &["workspace"]));
        }
        for PanelWords(panel, name, _, words) in self.panels.iter().filter_map(|panel| words_of(*panel)) {
            self.places_shelf.add(Target::Panel(*panel), &entry(Kind::Panel, self.panel_name(*panel, name), words));
        }
        if self.now.recording {
            self.places_shelf.add(Target::StopRecording, &entry(Kind::Panel, STOP_RECORDING, &["record", "video", "end", "save"]));
        } else if self.panels.contains(&Panel::Capture) {
            self.places_shelf.add(Target::Record, &entry(Kind::Panel, RECORD, &["recording", "video", "film", "window", "area"]));
        }
        if self.now.sharing {
            self.places_shelf.add(Target::StopSharing, &entry(Kind::Panel, STOP_SHARING, &["screen", "share", "cast", "present", "call"]));
        }
        true
    }

    /// What fits `text`, the best first.
    pub fn ask(&self, text: &str, kinds: &[Kind], forgiving: bool, timer: &TimerRuntime) -> Vec<Target> {
        let mut found: Vec<Target> = match kinds.is_empty() {
            true => Vec::new(),
            false => {
                let question = Question { text, kinds, most: MOST, forgiving, ..Question::default() };
                let shelves = [&self.windows_shelf, &self.apps_shelf, &self.places_shelf];
                spatil_find::ask(&shelves, &question).into_iter().map(|hit| hit.key).collect()
            }
        };
        if let Some((row, first)) = timer.row(text) {
            found.insert(if first { 0 } else { found.len() }, Target::Timer(row));
        }
        found
    }

    pub fn row<'a>(&'a self, target: &'a Target, apps: &'a [DrawerApp], timer: &TimerRuntime) -> Option<Row<'a>> {
        Some(match target {
            Target::App(id) => {
                let app = apps.iter().find(|app| app.id == *id)?;
                Row { picture: Picture::App(Some(id), &app.name), name: app.name.clone(), does: "New window".into(), kind: app.kind.clone() }
            }
            Target::Window(id) => {
                let window = self.windows.iter().find(|window| window.id == *id)?;
                let name = if window.title.is_empty() { &window.app_name } else { &window.title };
                let does = window.workspace.as_ref().map_or("Go to this window".into(), |place| format!("Go to this window in {place}"));
                Row { picture: Picture::App(window.app.as_deref(), &window.app_name), name: name.clone(), does, kind: window.app_name.clone() }
            }
            Target::Workspace(number) => {
                let workspace = self.workspaces.iter().find(|workspace| workspace.number == *number)?;
                let kind = match workspace.windows {
                    0 => "Empty".to_string(),
                    1 => "1 window".to_string(),
                    n => format!("{n} windows"),
                };
                Row { picture: Picture::Icon("windows"), name: workspace.name.clone(), does: "Go to this workspace".into(), kind }
            }
            Target::Panel(panel) => {
                let PanelWords(_, name, icon, _) = words_of(*panel)?;
                Row { picture: Picture::Icon(icon), name: self.panel_name(*panel, name).to_string(), does: "Open this panel".into(), kind: "Control centre".into() }
            }
            Target::Record => {
                Row { picture: Picture::Icon("record"), name: RECORD.into(), does: "Choose what to record, and its sound".into(), kind: "Capture".into() }
            }
            Target::StopRecording => {
                Row { picture: Picture::Icon("record"), name: STOP_RECORDING.into(), does: "It is saved as a video".into(), kind: String::new() }
            }
            Target::StopSharing => {
                Row { picture: Picture::Icon(SCREEN_ICON), name: STOP_SHARING.into(), does: "No app sees your screen any more".into(), kind: String::new() }
            }
            Target::Timer(row) => {
                let [name, does] = timer.says(row);
                Row { picture: Picture::Icon("timer"), name, does, kind: "Timer".into() }
            }
        })
    }
}

/// What the empty box says can be typed.
pub(crate) fn hint(kinds: &[Kind]) -> &'static str {
    match (kinds.contains(&Kind::App), kinds.contains(&Kind::Window), kinds.len()) {
        (_, _, 0) => "Start a timer",
        (true, _, 1) => "Find an app",
        (true, true, _) => "Find apps, windows and more",
        (true, false, _) => "Find apps and more",
        _ => "Find what is open",
    }
}

#[cfg(test)]
#[path = "tests/finds.rs"]
mod tests;
