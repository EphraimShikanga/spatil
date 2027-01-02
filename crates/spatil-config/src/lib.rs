//! Spatil's configuration: the schema, loading and editing it, and keybinding parsing.

mod apps;
mod battery;
mod bootstrap;
mod capture;
mod corner;
mod feel;
mod focused_orb;
mod habits;
pub mod edit;
pub mod keybindings;
mod loader;
pub mod old_names;
mod removed;
mod scene_mode;
mod search;
mod second_hand;
mod seeing;
mod state;
mod x11;

pub use apps::{Apps, Passwords};
pub use battery::BatteryWarnings;
pub use bootstrap::{EXAMPLE_CONFIG, bootstrap_config_dir};
pub use capture::{Capture, CaptureState, Quality, Recording, RecordingState};
pub use corner::Corner;
pub use focused_orb::FocusedOrb;
pub use habits::Habits;
pub use keybindings::{Action, Direction, KeyCombo, Magnify, MediaCommand, Modifier};
pub use scene_mode::SceneMode;
pub use search::{Search, Timer};
pub use second_hand::SecondHand;
pub use seeing::Seeing;
pub use state::{Hints, SessionState};
pub use x11::{X11, X11_PROGRAM};

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};

use serde::Deserialize;
use toml::Value;

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct SpatilConfig {
    pub general: General,
    /// `[[output]]`: one entry per monitor.
    pub output: Vec<OutputEntry>,
    pub outputs: Outputs,
    pub cursor: Cursor,
    pub keyboard: Keyboard,
    pub windows: Windows,
    pub scene_graph: SceneGraph,
    pub animation: Animation,
    pub input: Input,
    pub workspaces: Workspaces,
    pub shell: ShellConfig,
    pub search: Search,
    pub timer: Timer,
    pub capture: Capture,
    pub recording: Recording,
    pub autostart: Autostart,
    pub session: Session,
    pub x11: X11,
    pub passwords: Passwords,
    pub apps: Apps,
    pub battery: BatteryWarnings,
    pub seeing: Seeing,
    pub night_light: NightLightConfig,
    pub idle: IdleConfig,
    pub debug: DebugOptions,
    pub keybindings: HashMap<String, String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct ShellConfig {
    pub orb_enabled: bool,
    pub orb_corner: String,
    pub orb_size: f32,
    pub orb_margin: f32,
    pub orb_color: String,
    pub accent: String,
    pub idle_ms: u64,
    pub icon_theme: String,
    pub spotlight_fill: f32,
    pub font: String,
    pub font_size: f32,
    pub orb_clock: String,
    pub focused_orb: String,
    pub second_hand: String,
    /// How dark everything behind the app drawer gets, 0 to 0.9.
    pub drawer_dim: f32,
    pub hint_ms: f32,
    /// How long the pointer rests on something before its label shows.
    pub label_ms: f32,
    pub commands: Commands,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Commands {
    pub network: String,
    pub bluetooth: String,
    pub audio: String,
    pub battery: String,
}

impl Default for ShellConfig {
    fn default() -> Self {
        Self {
            orb_enabled: true,
            orb_corner: "bottom_right".to_string(),
            orb_size: 56.0,
            orb_margin: 20.0,
            orb_color: "#12161C".to_string(),
            accent: "#4A90E2".to_string(),
            idle_ms: 5000,
            icon_theme: String::new(),
            spotlight_fill: 0.55,
            font: "sans-serif".to_string(),
            font_size: 12.0,
            orb_clock: "analog".to_string(),
            focused_orb: "rim".to_string(),
            second_hand: "ticks".to_string(),
            drawer_dim: 0.55,
            hint_ms: 2200.0,
            label_ms: 450.0,
            commands: Commands::default(),
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct Input {
    pub world_modifier: String,
    /// Radians per pixel the mouse moves.
    pub look_speed: f32,
    /// World units per second.
    pub walk_speed: f32,
    /// "fly" | "fade": how you get from one window to another.
    pub travel: String,
    /// The longest a tap on a modifier lasts.
    pub tap_ms: f32,
    /// How long a switching key is held before you step back to choose.
    pub hold_ms: f32,
    /// How dark what you haven't chosen gets, 0 to 0.8.
    pub choice_dim: f32,
    /// How far one press of a volume key goes, in percent.
    pub volume_step: f32,
    pub drag_depth_speed: f32,
    pub invert_scroll: bool,
    pub focus_border_enabled: bool,
    /// "accent", or a colour of its own.
    pub focus_border_color: String,
    /// World units, not pixels.
    pub focus_border_width: f32,
    pub backdrop_dim_color: String,
    /// Read raw so a bad entry is reported and skipped instead of failing the whole file.
    pub touchpad: toml::Table,
    pub mouse: toml::Table,
    pub gestures: Gestures,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default)]
pub struct Gestures {
    /// False forwards every gesture to clients.
    pub enabled: bool,
    pub pan_speed: f32,
    pub pinch_speed: f32,
}

impl Default for Gestures {
    fn default() -> Self {
        Self { enabled: true, pan_speed: 1.0, pinch_speed: 1.0 }
    }
}

impl Gestures {
    /// `(pan_speed, pinch_speed)` with a bad value replaced by 1.0, and one message per bad value.
    pub fn speeds(&self) -> ((f32, f32), Vec<String>) {
        let mut errors = Vec::new();
        let mut check = |name: &str, v: f32| {
            if v.is_finite() && v > 0.0 {
                v
            } else {
                errors.push(format!("[input.gestures] {name} = {v}: expected a number above 0; using 1.0"));
                1.0
            }
        };
        let speeds = (check("pan_speed", self.pan_speed), check("pinch_speed", self.pinch_speed));
        (speeds, errors)
    }
}

impl Default for Input {
    fn default() -> Self {
        Self {
            world_modifier: "Super".to_string(),
            look_speed: 0.0025,
            walk_speed: 2.0,
            travel: "fly".to_string(),
            tap_ms: 400.0,
            hold_ms: 200.0,
            choice_dim: 0.35,
            volume_step: 5.0,
            drag_depth_speed: 0.05,
            invert_scroll: false,
            focus_border_enabled: true,
            focus_border_color: "accent".to_string(),
            focus_border_width: 0.004,
            backdrop_dim_color: "#000000".to_string(),
            touchpad: toml::Table::new(),
            mouse: toml::Table::new(),
            gestures: Gestures::default(),
        }
    }
}

impl Input {
    /// The focused window's outline. None while it is the accent's.
    pub fn border_color(&self) -> Option<[f32; 4]> {
        let color = self.focus_border_color.trim();
        (!color.eq_ignore_ascii_case("accent")).then(|| parse_hex_color(color))
    }

    pub fn modifier(&self) -> Modifier {
        Modifier::parse(&self.world_modifier).unwrap_or_else(|| {
            tracing::warn!(
                "unknown world_modifier {:?}; falling back to Super",
                self.world_modifier
            );
            Modifier::Logo
        })
    }

    /// How trips are made, with a message when the value is not one of the two.
    pub fn travel_mode(&self) -> (Travel, Option<String>) {
        match self.travel.as_str() {
            "fly" => (Travel::Fly, None),
            "fade" => (Travel::Fade, None),
            other => (Travel::Fly, Some(format!("[input] travel = {other:?}: expected fly | fade; using fly"))),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Travel {
    #[default]
    Fly,
    Fade,
}

/// How near windows and workspaces join, and how far they come apart, by hand.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(default)]
pub struct Workspaces {
    pub circle_size: f32,
    /// Widths of a window's place, as are the next three.
    pub join: f32,
    pub leave: f32,
    pub pair: f32,
    pub unpair: f32,
    /// Shares of the smaller circle's width.
    pub merge: f32,
    pub split: f32,
}

impl Default for Workspaces {
    fn default() -> Self {
        Self { circle_size: 1.2, join: 0.6, leave: 1.1, pair: 1.0, unpair: 1.4, merge: 0.15, split: 0.0 }
    }
}

impl Workspaces {
    /// With a bad value replaced, and one message per bad value. Letting go always takes a longer
    /// pull than joining, or a window on the line would flicker between the two.
    pub fn checked(&self) -> (Self, Vec<String>) {
        const LONGER: f32 = 0.05;
        let (usual, mut errors) = (Self::default(), Vec::new());
        let mut check = |name: &str, v: f32, [low, high]: [f32; 2], usual: f32| {
            if (low..=high).contains(&v) {
                return v;
            }
            errors.push(format!("[workspaces] {name} = {v}: expected a number from {low} to {high}; using {usual}"));
            usual
        };
        let mut kept = Self {
            circle_size: check("circle_size", self.circle_size, [0.5, 4.0], usual.circle_size),
            join: check("join", self.join, [0.1, 3.0], usual.join),
            leave: check("leave", self.leave, [0.1, 4.0], usual.leave),
            pair: check("pair", self.pair, [0.1, 3.0], usual.pair),
            unpair: check("unpair", self.unpair, [0.1, 4.0], usual.unpair),
            merge: check("merge", self.merge, [0.0, 0.9], usual.merge),
            split: check("split", self.split, [-1.0, 0.9], usual.split),
        };
        for (name, further, than, nearer) in [("leave", &mut kept.leave, "join", kept.join), ("unpair", &mut kept.unpair, "pair", kept.pair)] {
            if *further < nearer + LONGER {
                errors.push(format!("[workspaces] {name} = {further}: must be more than {than}; using {}", nearer + LONGER));
                *further = nearer + LONGER;
            }
        }
        if kept.split > kept.merge - LONGER {
            errors.push(format!("[workspaces] split = {}: must be less than merge; using {}", kept.split, kept.merge - LONGER));
            kept.split = kept.merge - LONGER;
        }
        (kept, errors)
    }
}

/// One `[[output]]` entry: which monitor it is for and how that monitor runs.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default)]
pub struct OutputEntry {
    /// A connector name ("DP-1"); empty: any connector.
    #[serde(rename = "match")]
    pub connector: String,
    /// EDID make, model and serial; each one empty matches any.
    pub make: String,
    pub model: String,
    pub serial: String,
    /// "auto", "WxH" or "WxH@Hz".
    pub mode: String,
    /// Top-left in the layout, logical pixels; absent: right of the others.
    pub position: Option<[i32; 2]>,
    pub scale: f64,
    /// "normal", "90", "180", "270", "flipped", "flipped-90", "flipped-180", "flipped-270".
    pub transform: String,
    pub enabled: bool,
    pub vrr: bool,
}

impl Default for OutputEntry {
    fn default() -> Self {
        Self {
            connector: String::new(),
            make: String::new(),
            model: String::new(),
            serial: String::new(),
            mode: "auto".to_string(),
            position: None,
            scale: 1.0,
            transform: "normal".to_string(),
            enabled: true,
            vrr: false,
        }
    }
}

/// What a monitor says it is, to find its `[[output]]` entry.
#[derive(Debug, Clone, Copy, Default)]
pub struct Monitor<'a> {
    pub connector: &'a str,
    pub make: &'a str,
    pub model: &'a str,
    pub serial: &'a str,
}

/// An output's rotation and mirroring, as `wl_output` names them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum OutputTransform {
    #[default]
    Normal,
    Rotate90,
    Rotate180,
    Rotate270,
    Flipped,
    Flipped90,
    Flipped180,
    Flipped270,
}

impl OutputTransform {
    pub const ALL: [Self; 8] = [
        Self::Normal,
        Self::Rotate90,
        Self::Rotate180,
        Self::Rotate270,
        Self::Flipped,
        Self::Flipped90,
        Self::Flipped180,
        Self::Flipped270,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Normal => "normal",
            Self::Rotate90 => "90",
            Self::Rotate180 => "180",
            Self::Rotate270 => "270",
            Self::Flipped => "flipped",
            Self::Flipped90 => "flipped-90",
            Self::Flipped180 => "flipped-180",
            Self::Flipped270 => "flipped-270",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|t| t.as_str().eq_ignore_ascii_case(value.trim()))
    }

    /// A quarter turn: width and height swap.
    pub fn swaps_axes(self) -> bool {
        matches!(self, Self::Rotate90 | Self::Rotate270 | Self::Flipped90 | Self::Flipped270)
    }
}

impl OutputEntry {
    /// Every criterion it names holds for `monitor`; an entry that names none matches nothing.
    pub fn matches(&self, monitor: &Monitor) -> bool {
        let criteria = [
            (self.connector.trim(), monitor.connector),
            (self.make.trim(), monitor.make),
            (self.model.trim(), monitor.model),
            (self.serial.trim(), monitor.serial),
        ];
        criteria.iter().any(|(want, _)| !want.is_empty())
            && criteria.iter().all(|(want, have)| want.is_empty() || want.eq_ignore_ascii_case(have.trim()))
    }

    /// The transform, with a message when the value is not one of the eight.
    pub fn transform_mode(&self) -> (OutputTransform, Option<String>) {
        match OutputTransform::parse(&self.transform) {
            Some(t) => (t, None),
            None => (
                OutputTransform::Normal,
                Some(format!(
                    "[[output]] transform = {:?}: expected normal | 90 | 180 | 270 | flipped | flipped-90 | flipped-180 | flipped-270; using normal",
                    self.transform
                )),
            ),
        }
    }

    /// The scale, kept to 0.5..=4.
    pub fn clamped_scale(&self) -> f64 {
        if self.scale.is_finite() { self.scale.clamp(0.5, 4.0) } else { 1.0 }
    }
}

/// How several screens look into the world, and which one holds the orb.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct Outputs {
    /// "continuous" | "independent" | "mirror".
    pub model: String,
    /// A connector name; empty: the laptop panel, then the first external.
    pub primary: String,
}

impl Default for Outputs {
    fn default() -> Self {
        Self { model: "continuous".to_string(), primary: String::new() }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum OutputModel {
    #[default]
    Continuous,
    Independent,
    Mirror,
}

impl OutputModel {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Continuous => "continuous",
            Self::Independent => "independent",
            Self::Mirror => "mirror",
        }
    }
}

impl Outputs {
    /// The model, with a message when the value is not one of the three.
    pub fn model_mode(&self) -> (OutputModel, Option<String>) {
        match self.model.as_str() {
            "continuous" => (OutputModel::Continuous, None),
            "independent" => (OutputModel::Independent, None),
            "mirror" => (OutputModel::Mirror, None),
            other => (
                OutputModel::Continuous,
                Some(format!("[outputs] model = {other:?}: expected continuous | independent | mirror; using continuous")),
            ),
        }
    }
}

impl SpatilConfig {
    /// The connector `[outputs] primary` names, if any.
    pub fn primary_connector(&self) -> Option<&str> {
        let primary = self.outputs.primary.trim();
        (!primary.is_empty()).then_some(primary)
    }

    /// The first `[[output]]` entry for `monitor`.
    pub fn output_for(&self, monitor: &Monitor) -> Option<&OutputEntry> {
        self.output.iter().find(|e| e.matches(monitor))
    }

    /// Which `[[output]]` entry, counted from the first, applies to `monitor`.
    pub fn output_index(&self, monitor: &Monitor) -> Option<usize> {
        self.output.iter().position(|e| e.matches(monitor))
    }
}

/// `""` and `0` mean unset: then `XCURSOR_THEME` / `XCURSOR_SIZE`, then "default" at 24.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct Cursor {
    pub theme: String,
    pub size: u32,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct Animation {
    pub enabled: bool,
    pub switch_ms: f32,
    pub open_ms: f32,
    pub close_ms: f32,
    pub travel_ms: f32,
    pub drawer_ms: f32,
    pub damping: f32,
    pub spring_stiffness: f32,
    pub spring_damping: f32,
    /// How hard a dialog is pulled after its parent window; 0 pins it rigidly.
    pub tether_stiffness: f32,
}

impl Default for Animation {
    fn default() -> Self {
        Self {
            enabled: true,
            switch_ms: 500.0,
            open_ms: 250.0,
            close_ms: 220.0,
            travel_ms: 420.0,
            drawer_ms: 620.0,
            damping: 0.02,
            spring_stiffness: 220.0,
            spring_damping: 22.0,
            tether_stiffness: 160.0,
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct General {
    /// Base name; resolved to `$XDG_RUNTIME_DIR/<socket_name>.sock`.
    pub socket_name: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct Keyboard {
    pub repeat_rate: i32,
    pub repeat_delay: i32,
    pub xkb_rules: String,
    pub xkb_model: String,
    /// One or more layouts, xkb's comma list (`"us,fr"`).
    pub xkb_layout: String,
    /// One variant per layout, same order (`",azerty"`).
    pub xkb_variant: String,
    pub xkb_options: String,
    pub numlock: bool,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct Windows {
    pub default_width: i32,
    pub default_height: i32,
    /// Map-postponement budget (ms) before a hidden window is revealed anyway.
    pub map_timeout_ms: u64,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct SceneGraph {
    pub mode: String,
    /// World units a minimized window sinks along the view.
    pub strata: Strata,
    pub aether: Aether,
}

impl Default for SceneGraph {
    fn default() -> Self {
        Self {
            mode: String::new(),
            strata: Strata::default(),
            aether: Aether::default(),
        }
    }
}

impl SceneGraph {
    pub fn scene_mode(&self) -> SceneMode {
        if self.mode.is_empty() {
            SceneMode::default()
        } else {
            SceneMode::from_config(&self.mode)
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct Strata {
    pub enable_shadows: bool,
    pub light_position: [f32; 3],
    pub grid_color: String,
    pub void_color: String,
    pub axis_color: String,
    pub grid_level: f32,
    pub grid_extent: f32,
    pub grid_spacing: f32,
    pub fog_density: f32,
    pub shadow_map_size: u32,
}

impl Default for Strata {
    fn default() -> Self {
        Self {
            enable_shadows: true,
            light_position: [1.0, 2.0, 1.0],
            grid_color: "#2A2A30".to_string(),
            void_color: "#0A0A0C".to_string(),
            axis_color: "#2A2A30".to_string(),
            grid_level: -0.6,
            grid_extent: 30.0,
            grid_spacing: 0.2,
            fog_density: 0.15,
            shadow_map_size: 2048,
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct Aether {
    pub void_color: String,
    pub particle_color: String,
    pub particle_count: u32,
    pub particle_size: f32,
    pub particle_opacity: f32,
    pub field_width: f32,
    pub field_height: f32,
    pub field_depth: f32,
    pub fog_density: f32,
    pub glass_alpha: f32,
    pub glass_tint: String,
    pub glass_tint_strength: f32,
}

impl Default for Aether {
    fn default() -> Self {
        Self {
            void_color: "#0F0F11".to_string(),
            particle_color: "#D1D1D6".to_string(),
            particle_count: 2000,
            particle_size: 0.015,
            particle_opacity: 0.8,
            field_width: 5.0,
            field_height: 3.0,
            field_depth: 8.0,
            fog_density: 0.15,
            glass_alpha: 0.95,
            glass_tint: "#12141A".to_string(),
            glass_tint_strength: 0.1,
        }
    }
}

/// A config file's text, without following its `include`s.
pub fn parse(src: &str) -> Result<SpatilConfig, String> {
    let mut table: toml::Table = toml::from_str(src).map_err(|e| e.to_string())?;
    old_names::rename(&mut table);
    Value::Table(table).try_into().map_err(|e: toml::de::Error| e.to_string())
}

/// What the agent is called until it can be given a name.
pub const AGENT_NAME: &str = "Agent";
/// The choices a client offers for `shell.idle_ms`.
pub const IDLE_CHOICES: [&str; 5] = ["3 seconds", "5 seconds", "10 seconds", "30 seconds", "Never"];
/// The choices a client offers for `shell.accent`.
pub const ACCENTS: [(&str, &str); 5] =
    [("Blue", "#4A90E2"), ("Teal", "#3BA99C"), ("Violet", "#8B7CF6"), ("Rose", "#D9708A"), ("Graphite", "#B8BFC9")];

/// Parses `#RRGGBB` / `#RRGGBBAA` into linear-space RGBA; invalid input yields
/// opaque black. The bytes are treated as sRGB and decoded for the sRGB swapchain.
pub fn parse_hex_color(hex: &str) -> [f32; 4] {
    fn srgb_to_linear(c: f32) -> f32 {
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    }
    let h = hex.trim().trim_start_matches('#');
    let byte = |i: usize| u8::from_str_radix(&h[i..i + 2], 16).ok().map(|v| v as f32 / 255.0);
    let (r, g, b, a) = match h.len() {
        6 => (byte(0), byte(2), byte(4), Some(1.0)),
        8 => (byte(0), byte(2), byte(4), byte(6)),
        _ => (None, None, None, None),
    };
    match (r, g, b, a) {
        (Some(r), Some(g), Some(b), Some(a)) => {
            [srgb_to_linear(r), srgb_to_linear(g), srgb_to_linear(b), a]
        }
        _ => {
            tracing::warn!("invalid hex color {hex:?}; falling back to black");
            [0.0, 0.0, 0.0, 1.0]
        }
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Autostart {
    /// Commands run once at startup via `sh -c`
    pub exec: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default)]
pub struct NightLightConfig {
    pub enabled: bool,
    /// Kelvin; 6500 is neutral, lower is warmer.
    pub temperature: f32,
}

impl Default for NightLightConfig {
    fn default() -> Self {
        Self { enabled: false, temperature: 4000.0 }
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default)]
pub struct DebugOptions {
    /// Real devices nested Spatil opens itself: "touchpad", "touchscreen", "switches",
    /// "power_button". Ignored on DRM.
    pub nested_devices: Vec<String>,
    /// Run the idle stages in nested Spatil too (dim and countdown, lock, a simulated screen
    /// off, a logged suspend).
    pub nested_idle: bool,
    /// Nested only: one window per entry, each an output, e.g. "1280x800@1, 1920x1080@1.5".
    pub nested_outputs: String,
    /// Nested only: the host connectors whose brightness the nested outputs drive over
    /// DDC/CI, the first for the first output. Empty keeps nested away from the host.
    pub nested_ddc: Vec<String>,
    /// DRM: the display waits for each frame's GPU work itself, instead of the CPU. Read at
    /// startup.
    pub scanout_fence: bool,
    /// Draw every screen at every refresh, even when nothing changes.
    pub always_draw: bool,
    /// Hand a fullscreen app's own picture to the screen when nothing else is to be seen.
    pub direct_scanout: bool,
}

impl Default for DebugOptions {
    fn default() -> Self {
        Self {
            nested_devices: Vec::new(),
            nested_idle: false,
            nested_outputs: String::new(),
            nested_ddc: Vec::new(),
            scanout_fence: false,
            always_draw: false,
            direct_scanout: true,
        }
    }
}

/// Seconds without input before each idle stage; 0 skips it.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default)]
pub struct IdleConfig {
    pub dim_after: u64,
    pub lock_after: u64,
    pub screen_off_after: u64,
    /// On AC power.
    pub suspend_after: u64,
    pub suspend_on_battery_after: u64,
    /// Once locked, if still idle.
    pub locked_screen_off_after: u64,
    /// The fraction of the current brightness the backlight dims to.
    pub dim_to: f32,
}

impl Default for IdleConfig {
    fn default() -> Self {
        Self {
            dim_after: 270,
            lock_after: 300,
            screen_off_after: 330,
            suspend_after: 0,
            suspend_on_battery_after: 900,
            locked_screen_off_after: 30,
            dim_to: 0.3,
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct Session {
    /// The ext-session-lock client run by the "lock" action, Super+L and the Session panel.
    pub lock_command: String,
    pub lock_before_sleep: bool,
    /// Shutting down, restarting and logging out ask every app to close first.
    pub ask_apps: bool,
    /// "menu": the power key opens the Session panel; "logind": logind's HandlePowerKey.
    pub power_key: String,
    /// "suspend" | "lock" | "screen_off" | "ignore"; all but "suspend" hold logind's lid inhibitor.
    pub lid_close: String,
    /// With a screen other than the panel on: "disable_panel" | "lock" | "suspend" | "ignore".
    pub lid_close_docked: String,
    /// Action strings run when the lid closes / opens; empty does nothing.
    pub on_lid_close: String,
    pub on_lid_open: String,
    /// Extra environment for everything Spatil starts, applied last: a value sets the
    /// variable, an empty string removes it.
    pub child_env: BTreeMap<String, String>,
}

impl Default for Session {
    fn default() -> Self {
        Self { lock_command: "hyprlock".to_string(), lock_before_sleep: true, ask_apps: true, power_key: "menu".to_string(),
            lid_close: "suspend".to_string(),
            lid_close_docked: "disable_panel".to_string(),
            on_lid_close: String::new(),
            on_lid_open: String::new(),
            child_env: BTreeMap::new(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PowerKey {
    Menu,
    Logind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LidCloseDocked {
    DisablePanel,
    Lock,
    Suspend,
    Ignore,
}

impl LidCloseDocked {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::DisablePanel => "disable_panel",
            Self::Lock => "lock",
            Self::Suspend => "suspend",
            Self::Ignore => "ignore",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LidClose {
    Suspend,
    Lock,
    ScreenOff,
    Ignore,
}

impl LidClose {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Suspend => "suspend",
            Self::Lock => "lock",
            Self::ScreenOff => "screen_off",
            Self::Ignore => "ignore",
        }
    }
}

impl Session {
    /// The power key mode, with a message when the value is not one of the two.
    pub fn power_key_mode(&self) -> (PowerKey, Option<String>) {
        match self.power_key.as_str() {
            "menu" => (PowerKey::Menu, None),
            "logind" => (PowerKey::Logind, None),
            other => (PowerKey::Menu, Some(format!("[session] power_key = {other:?}: expected menu | logind; using menu"))),
        }
    }

    /// What closing the lid does, with a message when the value is not one of the four.
    pub fn lid_close_mode(&self) -> (LidClose, Option<String>) {
        match self.lid_close.as_str() {
            "suspend" => (LidClose::Suspend, None),
            "lock" => (LidClose::Lock, None),
            "screen_off" => (LidClose::ScreenOff, None),
            "ignore" => (LidClose::Ignore, None),
            other => (
                LidClose::Suspend,
                Some(format!("[session] lid_close = {other:?}: expected suspend | lock | screen_off | ignore; using suspend")),
            ),
        }
    }

    /// What closing the lid does while docked, with a message when the value is not one of the four.
    pub fn lid_close_docked_mode(&self) -> (LidCloseDocked, Option<String>) {
        match self.lid_close_docked.as_str() {
            "disable_panel" => (LidCloseDocked::DisablePanel, None),
            "lock" => (LidCloseDocked::Lock, None),
            "suspend" => (LidCloseDocked::Suspend, None),
            "ignore" => (LidCloseDocked::Ignore, None),
            other => (
                LidCloseDocked::DisablePanel,
                Some(format!(
                    "[session] lid_close_docked = {other:?}: expected disable_panel | lock | suspend | ignore; using disable_panel"
                )),
            ),
        }
    }

    /// The action for a lid change: `Ok(None)` when empty, `Err` with a message when unparsable.
    pub fn lid_action(key: &str, value: &str) -> Result<Option<Action>, String> {
        if value.trim().is_empty() {
            return Ok(None);
        }
        Action::parse(value)
            .map(Some)
            .ok_or_else(|| format!("[session] {key} = {value:?}: not an action; ignoring it"))
    }
}

impl Default for General {
    fn default() -> Self {
        Self {
            socket_name: "spatil-0".to_string(),
        }
    }
}

impl Default for Keyboard {
    fn default() -> Self {
        Self {
            repeat_rate: 25,
            repeat_delay: 200,
            xkb_rules: String::new(),
            xkb_model: "pc105".to_string(),
            xkb_layout: "us".to_string(),
            xkb_variant: String::new(),
            xkb_options: String::new(),
            numlock: false,
        }
    }
}

impl Keyboard {
    /// Whether going from `self` to `next` needs a new keymap.
    pub fn keymap_changed(&self, next: &Keyboard) -> bool {
        self.xkb_rules != next.xkb_rules
            || self.xkb_model != next.xkb_model
            || self.xkb_layout != next.xkb_layout
            || self.xkb_variant != next.xkb_variant
            || self.xkb_options != next.xkb_options
            || self.numlock != next.numlock
    }
}

impl Default for Windows {
    fn default() -> Self {
        Self {
            default_width: 800,
            default_height: 600,
            map_timeout_ms: 80,
        }
    }
}

impl Default for SpatilConfig {
    fn default() -> Self {
        Self {
            general: General::default(),
            output: Vec::new(),
            outputs: Outputs::default(),
            cursor: Cursor::default(),
            keyboard: Keyboard::default(),
            windows: Windows::default(),
            scene_graph: SceneGraph::default(),
            animation: Animation::default(),
            input: Input::default(),
            workspaces: Workspaces::default(),
            shell: ShellConfig::default(),
            autostart: Autostart::default(),
            session: Session::default(),
            x11: X11::default(),
            passwords: Passwords::default(),
            apps: Apps::default(),
            battery: BatteryWarnings::default(),
            seeing: Seeing::default(),
            night_light: NightLightConfig::default(),
            idle: IdleConfig::default(),
            search: Search::default(),
            timer: Timer::default(),
            capture: Capture::default(),
            recording: Recording::default(),
            debug: DebugOptions::default(),
            keybindings: default_keybindings(),
        }
    }
}

fn default_keybindings() -> HashMap<String, String> {
    let workspaces = (1..=9).map(|n| (format!("Super+{n}"), format!("workspace {n}")));
    let keys = [
        ("Super".to_string(), "app_drawer".to_string()),
        ("Super+c".to_string(), "control_centre".to_string()),
        ("Super+Return".to_string(), "exec kitty".to_string()),
        ("Super+q".to_string(), "close_window".to_string()),
        ("Super+Shift+q".to_string(), "quit".to_string()),
        ("Super+Tab".to_string(), "next_workspace".to_string()),
        ("Super+Shift+Tab".to_string(), "prev_workspace".to_string()),
        ("Super+m".to_string(), "workspace_menu".to_string()),
        ("Super+Left".to_string(), "focus left".to_string()),
        ("Super+Right".to_string(), "focus right".to_string()),
        ("Super+Up".to_string(), "focus up".to_string()),
        ("Super+Down".to_string(), "focus down".to_string()),
        ("Alt+Tab".to_string(), "focus_next".to_string()),
        ("Alt+Shift+Tab".to_string(), "focus_prev".to_string()),
        ("Super+Shift+Left".to_string(), "move_window left".to_string()),
        ("Super+Shift+Right".to_string(), "move_window right".to_string()),
        ("Super+Shift+Up".to_string(), "move_window up".to_string()),
        ("Super+Shift+Down".to_string(), "move_window down".to_string()),
        ("Super+o".to_string(), "next_monitor".to_string()),
        ("Super+space".to_string(), "toggle_group".to_string()),
        ("Super+Shift+space".to_string(), "tile_floor".to_string()),
        ("Super+f".to_string(), "fullscreen".to_string()),
        ("Super+Prior".to_string(), "look up".to_string()),
        ("Super+Next".to_string(), "look down".to_string()),
        ("Super+equal".to_string(), "step closer".to_string()),
        ("Super+minus".to_string(), "step back".to_string()),
        ("Super+0".to_string(), "reset_view".to_string()),
        ("XF86AudioRaiseVolume".to_string(), "volume up".to_string()),
        ("XF86AudioLowerVolume".to_string(), "volume down".to_string()),
        ("XF86AudioMute".to_string(), "volume mute".to_string()),
        ("XF86AudioMicMute".to_string(), "mic mute".to_string()),
        ("XF86MonBrightnessUp".to_string(), "brightness up".to_string()),
        ("XF86MonBrightnessDown".to_string(), "brightness down".to_string()),
        ("XF86AudioPlay".to_string(), "media play_pause".to_string()),
        ("XF86AudioPause".to_string(), "media pause".to_string()),
        ("XF86AudioNext".to_string(), "media next".to_string()),
        ("XF86AudioPrev".to_string(), "media previous".to_string()),
        ("XF86AudioStop".to_string(), "media stop".to_string()),
        ("Super+L".to_string(), "lock".to_string()),
        ("Print".to_string(), "screenshot".to_string()),
        ("Shift+Print".to_string(), "screenshot area".to_string()),
        ("Alt+Print".to_string(), "screenshot window".to_string()),
        ("Super+Print".to_string(), "bug_bundle".to_string()),
    ];
    let magnifier = keybindings::MAGNIFIER_KEYS.map(|(keys, action)| (keys.to_string(), action.to_string()));
    keys.into_iter().chain(workspaces).chain(magnifier).collect()
}

impl SpatilConfig {
    /// Nothing flies, grows or slides: what changes fades, or with animations off is simply there.
    pub fn reduced_motion(&self) -> bool {
        !self.animation.enabled || self.input.travel_mode().0 == Travel::Fade
    }

    pub fn config_path() -> Option<PathBuf> {
        dirs::config_dir().map(|dir| dir.join("spatil").join("spatil.toml"))
    }

    pub fn config_dir() -> Option<PathBuf> {
        Self::config_path().and_then(|p| p.parent().map(Path::to_path_buf))
    }

    /// Loads the config for startup: like [`Self::try_load`] but never fails,
    /// falling back to [`Default`] (with a warning) on any error.
    pub fn load() -> Self {
        Self::try_load().unwrap_or_else(|err| {
            tracing::warn!("{err}; using built-in defaults");
            Self::default()
        })
    }

    /// Reads, resolves `include`s, and parses the config. `Ok(Default)` when no
    /// file exists yet (first run); `Err` on a read/parse/merge failure — the
    /// hot-reload path uses this to keep the last-good config instead of
    /// reverting to defaults on a mid-edit typo.
    pub fn try_load() -> Result<Self, String> {
        let Some(path) = Self::config_path() else {
            return Ok(Self::default());
        };
        match std::fs::metadata(&path) {
            Ok(_) => {}
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                tracing::info!("no config file at {}; using defaults", path.display());
                return Ok(Self::default());
            }
            Err(err) => return Err(format!("cannot access {} ({err})", path.display())),
        }

        let table = loader::load_with_includes(&path)?;
        if table.contains_key("display") {
            tracing::warn!("[display] is no longer read: the output mode is the hardware's; choose a mode with [[output]] mode");
        }
        for warning in removed::warnings(&table) {
            tracing::warn!("{warning}");
        }
        let mut config: SpatilConfig = Value::Table(table)
            .try_into()
            .map_err(|err| format!("invalid config: {err}"))?;
        for error in feel::check(&mut config).into_iter().chain(search::check(&mut config)) {
            tracing::warn!("{error}");
        }
        tracing::info!("loaded configuration from {}", path.display());
        Ok(config)
    }

    /// Compiles the raw `keybindings` map into matchable combos, skipping (with a
    /// warning) any entry whose combo or action fails to parse. With the orb off ("Use my own
    /// shell instead") `lock` is left unbound, so the user's shell owns Super+L.
    pub fn compile_keybindings(&self) -> HashMap<KeyCombo, Action> {
        let mut out = HashMap::with_capacity(self.keybindings.len());
        // A table from before a tap on Super did anything still opens the drawer with it.
        let super_tap = KeyCombo::parse("Super");
        let mut named = HashSet::new();
        for (combo_str, action_str) in &self.keybindings {
            let Some(combo) = KeyCombo::parse(combo_str) else {
                tracing::warn!("ignoring keybinding with unknown key combo: {combo_str:?}");
                continue;
            };
            named.insert(combo);
            if action_str.trim() == "none" {
                continue;
            }
            let now = old_names::action(action_str.trim());
            if now != action_str.trim() {
                tracing::info!("the action {action_str:?} is now called {now:?}; {combo_str:?} still works as it is");
            }
            let Some(action) = Action::parse(action_str) else {
                match removed::action(action_str) {
                    Some(instead) => tracing::warn!("ignoring keybinding {combo_str:?}: the action {action_str:?} was removed; {instead}"),
                    None => tracing::warn!("ignoring keybinding {combo_str:?} with unknown action: {action_str:?}"),
                }
                continue;
            };
            if matches!(action, Action::Lock | Action::AppDrawer | Action::ControlCentre) && !self.shell.orb_enabled {
                continue;
            }
            out.insert(combo, action);
        }
        if let Some(tap) = super_tap.filter(|tap| !named.contains(tap) && self.shell.orb_enabled) {
            out.insert(tap, Action::AppDrawer);
        }
        // Who needs it can't be left without it by a table from before it was there.
        for (keys, action) in keybindings::MAGNIFIER_KEYS {
            if let (Some(combo), Some(action)) = (KeyCombo::parse(keys), Action::parse(action))
                && !named.contains(&combo)
                && !out.values().any(|bound| *bound == action)
            {
                out.insert(combo, action);
            }
        }
        out
    }
}

#[cfg(test)]
#[path = "tests/lib.rs"]
mod tests;
