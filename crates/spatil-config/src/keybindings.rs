use std::str::FromStr;


use crate::{Corner, SceneMode};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Left,
    Right,
    Up,
    Down,
}

impl FromStr for Direction {
    type Err = ();

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "left" => Ok(Self::Left),
            "right" => Ok(Self::Right),
            "up" => Ok(Self::Up),
            "down" => Ok(Self::Down),
            _ => Err(()),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Adjust {
    Increase,
    Decrease,
}

impl Adjust {
    pub fn sign(self) -> f32 {
        match self {
            Self::Increase => 1.0,
            Self::Decrease => -1.0,
        }
    }
}

/// What a media key asks of the player the crown shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaCommand {
    PlayPause,
    Pause,
    Play,
    Next,
    Previous,
    Stop,
}

impl FromStr for MediaCommand {
    type Err = ();

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Ok(match s {
            "play_pause" => Self::PlayPause,
            "pause" => Self::Pause,
            "play" => Self::Play,
            "next" => Self::Next,
            "previous" => Self::Previous,
            "stop" => Self::Stop,
            _ => return Err(()),
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    Exec(String),
    Hook(String),
    CloseWindow,
    Quit,
    ToggleScene,
    SetScene(SceneMode),
    ChangeVt(i32),
    Focus(Direction),
    /// Alt+Tab-style switching, most recent first; Alt's release commits.
    FocusNext,
    FocusPrev,
    /// The last village, or a choice of them while the modifier is held.
    NextVillage,
    PrevVillage,
    Village(u32),
    /// Rename or delete the workspace you are in.
    WorkspaceMenu,
    /// Turns you until this window is on the next monitor.
    NextMonitor,
    MoveWindow(Direction),
    /// The focused windows go back to their places, or come forward again.
    ToggleGroup,
    /// Tiles the windows on the floor you're at.
    TileFloor,
    Fullscreen,
    Minimize,
    /// Walks one step forward or back.
    Step(Adjust),
    /// Looks one step up or down.
    Look(Adjust),
    ResetView,
    OrbCorner(Corner),
    /// The agent's talk key: hold to talk, tap to type.
    Agent,
    /// 5% on the default sink.
    Volume(Adjust),
    VolumeMute,
    MicMute,
    Brightness(Adjust),
    Media(MediaCommand),
    Lock,
    Layout(LayoutStep),
    /// A PNG in the pictures folder.
    Screenshot(Shot),
    /// The next frame, the scene and the log, in a folder under the state dir.
    BugBundle,
    /// Starts a recording, or stops the one that runs.
    Record,
    /// Nobody sees your screen any more.
    StopSharing,
    /// Every output off until input or an explicit power-on.
    ScreenOff,
    /// Opens the drawer with every app, or closes it.
    AppDrawer,
    ControlCentre,
    Magnifier(Magnify),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Magnify {
    Larger,
    Smaller,
    Off,
}

/// The magnifier's keys, in a table that says nothing of them too.
pub const MAGNIFIER_KEYS: [(&str, &str); 3] =
    [("Super+Alt+equal", "magnifier larger"), ("Super+Alt+minus", "magnifier smaller"), ("Super+Alt+0", "magnifier off")];

/// What a screenshot is of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shot {
    /// The screen the pointer is on.
    View,
    /// A piece of it, chosen first.
    Area,
    /// The window in use.
    Window,
    /// The workspace you are in.
    Workspace,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LayoutStep {
    Next,
    Prev,
}

impl Action {
    pub fn parse(s: &str) -> Option<Self> {
        let s = crate::old_names::action(s.trim());
        if let Some((verb, arg)) = s.split_once(char::is_whitespace) {
            let arg = arg.trim();
            if arg.is_empty() {
                return None;
            }
            return match verb {
                "exec" => Some(Action::Exec(arg.to_string())),
                "hook" => Some(Action::Hook(arg.to_string())),
                "change_vt" => arg.parse().ok().map(Action::ChangeVt),
                "set_scene" => arg.parse().ok().map(Action::SetScene),
                "focus" => arg.parse().ok().map(Action::Focus),
                "move_window" => arg.parse().ok().map(Action::MoveWindow),
                "workspace" => arg.parse().ok().filter(|n| *n > 0).map(Action::Village),
                "orb" => Corner::parse(arg).map(Action::OrbCorner),
                "step" => match arg {
                    "closer" => Some(Action::Step(Adjust::Increase)),
                    "back" => Some(Action::Step(Adjust::Decrease)),
                    _ => None,
                },
                "volume" => match arg {
                    "up" => Some(Action::Volume(Adjust::Increase)),
                    "down" => Some(Action::Volume(Adjust::Decrease)),
                    "mute" => Some(Action::VolumeMute),
                    _ => None,
                },
                "mic" if arg == "mute" => Some(Action::MicMute),
                "media" => arg.parse().ok().map(Action::Media),
                "brightness" => match arg {
                    "up" => Some(Action::Brightness(Adjust::Increase)),
                    "down" => Some(Action::Brightness(Adjust::Decrease)),
                    _ => None,
                },
                "layout" => match arg {
                    "next" => Some(Action::Layout(LayoutStep::Next)),
                    "prev" | "previous" => Some(Action::Layout(LayoutStep::Prev)),
                    _ => None,
                },
                "screenshot" => match arg {
                    "area" => Some(Action::Screenshot(Shot::Area)),
                    "window" => Some(Action::Screenshot(Shot::Window)),
                    "workspace" => Some(Action::Screenshot(Shot::Workspace)),
                    _ => None,
                },
                "magnifier" => match arg {
                    "larger" => Some(Action::Magnifier(Magnify::Larger)),
                    "smaller" => Some(Action::Magnifier(Magnify::Smaller)),
                    "off" => Some(Action::Magnifier(Magnify::Off)),
                    _ => None,
                },
                "look" => match arg {
                    "up" => Some(Action::Look(Adjust::Increase)),
                    "down" => Some(Action::Look(Adjust::Decrease)),
                    _ => None,
                },
                _ => None,
            };
        }
        match s {
            "close_window" | "close" => Some(Action::CloseWindow),
            "quit" | "exit" => Some(Action::Quit),
            "toggle_scene" => Some(Action::ToggleScene),
            "toggle_group" => Some(Action::ToggleGroup),
            "tile_floor" => Some(Action::TileFloor),
            "fullscreen" => Some(Action::Fullscreen),
            "minimize" => Some(Action::Minimize),
            "focus_next" => Some(Action::FocusNext),
            "focus_prev" => Some(Action::FocusPrev),
            "next_workspace" => Some(Action::NextVillage),
            "prev_workspace" => Some(Action::PrevVillage),
            "workspace_menu" => Some(Action::WorkspaceMenu),
            "next_monitor" => Some(Action::NextMonitor),
            "reset_view" => Some(Action::ResetView),
            "agent" => Some(Action::Agent),
            "lock" => Some(Action::Lock),
            "screenshot" => Some(Action::Screenshot(Shot::View)),
            "bug_bundle" => Some(Action::BugBundle),
            "record" => Some(Action::Record),
            "stop_sharing" => Some(Action::StopSharing),
            "screen_off" => Some(Action::ScreenOff),
            "app_drawer" => Some(Action::AppDrawer),
            "control_centre" => Some(Action::ControlCentre),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Modifier {
    Ctrl,
    Alt,
    Shift,
    Logo,
}

impl Modifier {
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "super" | "logo" | "win" | "mod" | "mod4" => Some(Self::Logo),
            "ctrl" | "control" => Some(Self::Ctrl),
            "alt" | "mod1" | "meta" => Some(Self::Alt),
            "shift" => Some(Self::Shift),
            _ => None,
        }
    }

    /// The key that stands for it when it is tapped on its own.
    fn key(self) -> u32 {
        match self {
            Self::Shift => KEY_SHIFT_L,
            Self::Ctrl => KEY_CONTROL_L,
            Self::Alt => KEY_ALT_L,
            Self::Logo => KEY_SUPER_L,
        }
    }
}

/// A normalized modifier + keysym chord used as the keybinding lookup key.
/// Uppercase ASCII letters fold to lowercase so a parsed config string and a
/// live keypress (with Shift tracked separately) agree.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct KeyCombo {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub logo: bool,
    pub sym: u32,
}

impl KeyCombo {
    /// Parses `"Super+Shift+Return"`: the last `+`-token is the key, the rest are
    /// modifiers. A modifier's name alone is a tap on it. Case-insensitive. `None` if a name is
    /// unrecognized.
    pub fn parse(s: &str) -> Option<Self> {
        let mut ctrl = false;
        let mut alt = false;
        let mut shift = false;
        let mut logo = false;

        let parts: Vec<&str> = s.split('+').map(str::trim).filter(|p| !p.is_empty()).collect();
        let (key, mods) = parts.split_last()?;

        for m in mods {
            match Modifier::parse(m) {
                Some(Modifier::Logo) => logo = true,
                Some(Modifier::Ctrl) => ctrl = true,
                Some(Modifier::Alt) => alt = true,
                Some(Modifier::Shift) => shift = true,
                None => {
                    tracing::warn!("unknown modifier {m:?} in keybinding {s:?}");
                    return None;
                }
            }
        }

        let alone = Modifier::parse(key).filter(|_| mods.is_empty()).map(Modifier::key);
        let sym = alone.unwrap_or_else(|| keysym_from_name(key));
        if sym == 0 {
            return None;
        }

        Some(Self { ctrl, alt, shift, logo, sym }.normalized())
    }

    /// A tap on this key, if it is a modifier: down and up with nothing else in between.
    pub fn tap(sym: u32) -> Option<Self> {
        let combo = Self { ctrl: false, alt: false, shift: false, logo: false, sym }.normalized();
        matches!(combo.sym, KEY_SHIFT_L | KEY_CONTROL_L | KEY_ALT_L | KEY_SUPER_L).then_some(combo)
    }

    pub fn normalized(mut self) -> Self {
        if (0x41..=0x5a).contains(&self.sym) {
            self.sym += 0x20;
        }
        // Shift+Tab produces ISO_Left_Tab; a binding names it "Shift+Tab".
        if self.sym == KEY_ISO_LEFT_TAB {
            self.sym = KEY_TAB;
        }
        // With Alt held, keyboards send Print as SysRq.
        if self.sym == KEY_SYS_REQ {
            self.sym = KEY_PRINT;
        }
        // Either side's modifier is the same key to a tap. AltGr is no Alt.
        self.sym = match self.sym {
            KEY_SHIFT_R => KEY_SHIFT_L,
            KEY_CONTROL_R => KEY_CONTROL_L,
            KEY_ALT_R => KEY_ALT_L,
            KEY_SUPER_R => KEY_SUPER_L,
            sym => sym,
        };
        self
    }
}

const KEY_TAB: u32 = 0xff09;
const KEY_PRINT: u32 = 0xff61;
const KEY_SYS_REQ: u32 = 0xff15;
const KEY_ISO_LEFT_TAB: u32 = 0xfe20;
const KEY_SHIFT_L: u32 = 0xffe1;
const KEY_SHIFT_R: u32 = 0xffe2;
const KEY_CONTROL_L: u32 = 0xffe3;
const KEY_CONTROL_R: u32 = 0xffe4;
const KEY_ALT_L: u32 = 0xffe9;
const KEY_ALT_R: u32 = 0xffea;
const KEY_SUPER_L: u32 = 0xffeb;
const KEY_SUPER_R: u32 = 0xffec;

#[cfg(not(target_arch = "wasm32"))]
fn keysym_from_name(name: &str) -> u32 {
    use xkbcommon::xkb;
    xkb::keysym_from_name(name, xkb::KEYSYM_CASE_INSENSITIVE).raw()
}

#[cfg(target_arch = "wasm32")]
fn keysym_from_name(_name: &str) -> u32 {
    0
}

#[cfg(test)]
#[path = "tests/keybindings.rs"]
mod tests;
