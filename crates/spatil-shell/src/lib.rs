//! The shell: the orb, its control centre and its on-screen displays, drawn from a plain model of the system.

pub mod agent;
pub mod banner;
pub mod card;
pub mod chooser;
pub mod choosing;
pub mod closing;
pub mod control;
pub mod crown;
pub mod drawer;
pub mod finds;
pub mod flight;
pub mod frame;
pub mod geom;
pub mod idle;
pub mod level;
pub mod low_battery;
pub mod markup;
pub mod menu;
pub mod module;
pub mod orb;
pub mod overview;
pub mod panels;
pub mod password;
pub mod picker;
pub mod sample;
pub mod signs;
pub mod system;
pub mod recording;
pub mod keys;
mod scroll;
pub mod timer;
pub mod tooltip;
pub mod tuck;
pub mod wifi_panel;

use spatil_hud::hudlog::HudLog;
use spatil_hud::menu::MenuRuntime;
use spatil_hud::orb::{Flight, OrbParams};
use spatil_hud::render::HudRenderer;
use spatil_hud::tone::Look;

use agent::AgentRuntime;
use banner::BannerRuntime;
use card::{CardRuntime, Panel};
use control::ControlData;
use crown::CrownRuntime;
use drawer::DrawerRuntime;
use frame::OrbFrame;
use geom::{Point, Rect};
use level::LevelRuntime;
use module::ModuleId;
use orb::OrbRuntime;
use sample::{Demo, Source};
use system::{Request, Sources, System};
use chooser::Chooser;
use tooltip::TooltipRuntime;
use tuck::{Reach, Tuck};

/// The config the shell draws and moves by.
#[derive(Debug, Clone, PartialEq)]
pub struct Theme {
    pub font: String,
    pub font_size: f32,
    pub stiffness: f32,
    pub damping: f32,
    /// Animations are off: the orb changes size without moving.
    pub still: bool,
    /// Nothing flies or slides: the app drawer fades in where it belongs.
    pub fades: bool,
    /// How long a hint stays.
    pub hint_ms: f32,
    /// How long the pointer rests before a label shows.
    pub label_ms: f32,
    /// How long the app drawer takes to open, in seconds.
    pub drawer_s: f32,
    /// How dark the drawer's monitor gets behind it.
    pub drawer_dim: f32,
    /// What the drawer's box finds besides timers.
    pub finds: Vec<spatil_find::Kind>,
    pub forgive_typos: bool,
    pub timer_line: bool,
    pub timer_line_width: f32,
    /// A finished timer also shows over a fullscreen window and with Focus on.
    pub timer_interrupts: bool,
    /// Percent left at the first and the last warning.
    pub battery_warns_at: [f32; 2],
}

impl Theme {
    pub fn from_config(config: &spatil_config::SpatilConfig) -> Self {
        Self {
            font: config.shell.font.clone(),
            font_size: config.shell.font_size,
            stiffness: config.animation.spring_stiffness,
            damping: config.animation.spring_damping,
            still: !config.animation.enabled,
            fades: config.reduced_motion(),
            hint_ms: config.shell.hint_ms,
            label_ms: config.shell.label_ms,
            drawer_s: config.animation.drawer_ms / 1000.0,
            drawer_dim: config.shell.drawer_dim,
            finds: finds::KINDS.into_iter().filter(|(name, _)| config.search.finds(name)).map(|(_, kind)| kind).collect(),
            forgive_typos: config.search.forgive_typos,
            timer_line: config.timer.line,
            timer_line_width: config.timer.line_width,
            timer_interrupts: config.timer.interrupts,
            battery_warns_at: [config.battery.warn_at, config.battery.last_warn_at],
        }
    }
}

pub struct Shell {
    // What the host sets before each frame and input event.
    pub theme: Theme,
    pub params: OrbParams,
    /// The host's monotonic clock.
    pub now_ms: f64,
    /// Since the last frame, however long that was; what moves steps by less after a rest. Zero: the same.
    pub passed_ms: f32,
    pub seconds_of_day: f32,
    pub idle_for_ms: f32,
    /// The part of the screen no panel reserves.
    pub zone: Rect,
    pub pointer: Point,
    pub locked: bool,
    /// Something has the whole screen: the orb and all its HUD are away.
    pub stands_aside: bool,
    /// Windows fill the orb's screen.
    pub focused: bool,
    /// The gap round them, in the shell's units.
    pub gap: f32,
    /// What the amber arc is about, besides a low battery.
    pub trouble: Vec<String>,
    pub recording: Option<recording::Running>,
    pub reach: Reach,
    /// The apps whose idle inhibitors count now, by name.
    pub kept_by: Vec<String>,
    /// Messages wait, as with Focus, because somebody sees your screen.
    pub messages_wait: bool,
    /// The world is dimmed for idle: arrivals fold straight into the rim dot.
    pub dimmed: bool,
    /// The dim's countdown, while one runs.
    pub idle_countdown: Option<idle::IdleCountdown>,
    /// The scene's name on the World toggle and the Map.
    pub world: &'static str,

    // The system, as shown.
    pub control: ControlData,
    pub system: System,
    pub sources: Sources,
    /// `control` is sample data, which the shell changes itself instead of asking.
    pub sampled: bool,
    /// The data of every panel that has no backend, and of every panel while `sampled`.
    pub demo: Demo,
    /// What the Capture panel is set to.
    pub capture: sample::Capture,
    /// Each module's tooltip.
    pub module_names: Vec<(ModuleId, String)>,

    pub orb: OrbRuntime,
    tuck: Tuck,
    pub agent: AgentRuntime,
    pub banner: BannerRuntime,
    pub card: CardRuntime,
    pub crown: CrownRuntime,
    pub drawer: DrawerRuntime,
    pub password: password::PasswordRuntime,
    /// The last one drawn in a field of the shell's own.
    caret: Option<[f32; 4]>,
    pub closing: closing::ClosingRuntime,
    pub level: LevelRuntime,
    pub timer: timer::TimerRuntime,
    pub battery: low_battery::BatteryRuntime,
    pub menu: MenuRuntime,
    pub tooltip: TooltipRuntime,
    chooser: Chooser,
    /// The modules drawn this frame, for clicks.
    pub module_slots: Vec<(ModuleId, [f32; 4])>,

    /// The orb as last ticked and drawn; none while it is off or away.
    pub frame: Option<OrbFrame>,
    /// The idle cursor on its way to becoming the second hand.
    pub flight: Option<Flight>,
    pub hud_log: HudLog,
    /// What the host has still to do.
    pub requests: Vec<Request>,
}

/// When something of the shell changes by itself, on `Shell::now_ms`.
pub type Next = spatil_world::next::Next<f64>;

impl Shell {
    /// Everything on this thread is drawn as `config` says from here on.
    pub fn new(config: &spatil_config::SpatilConfig) -> Self {
        Look::from_config(config).wear();
        Self {
            theme: Theme::from_config(config),
            params: OrbParams::from_config(&config.shell),
            now_ms: 0.0,
            passed_ms: 0.0,
            seconds_of_day: 0.0,
            idle_for_ms: 0.0,
            zone: Rect::default(),
            pointer: Point::default(),
            locked: false,
            stands_aside: false,
            focused: false,
            gap: 8.0,
            reach: Reach::Free,
            kept_by: Vec::new(),
            messages_wait: false,
            dimmed: false,
            idle_countdown: None,
            world: "Strata",
            control: ControlData::default(),
            system: System::default(),
            sources: Sources::DEMO,
            sampled: false,
            demo: Demo::design(),
            capture: sample::Capture::default(),
            module_names: Vec::new(),
            orb: OrbRuntime::default(),
            trouble: Vec::new(),
            recording: None,
            tuck: Tuck::default(),
            agent: AgentRuntime::default(),
            banner: BannerRuntime::default(),
            card: CardRuntime::default(),
            crown: CrownRuntime::default(),
            drawer: DrawerRuntime::default(),
            password: Default::default(),
            caret: None,
            closing: Default::default(),
            level: LevelRuntime::default(),
            timer: timer::TimerRuntime::default(),
            battery: Default::default(),
            menu: MenuRuntime::default(),
            tooltip: TooltipRuntime::default(),
            chooser: Chooser::default(),
            module_slots: Vec::new(),
            frame: None,
            flight: None,
            hud_log: HudLog::default(),
            requests: Vec::new(),
        }
    }

    /// The theme and the orb from a changed config.
    pub fn configure(&mut self, config: &spatil_config::SpatilConfig) {
        Look::from_config(config).wear();
        self.theme = Theme::from_config(config);
        self.params = OrbParams::from_config(&config.shell);
    }

    /// Shows the design's sample data in place of a system.
    pub fn use_samples(&mut self) {
        self.sampled = true;
        self.sources = Sources::DEMO;
        self.control = sample::control();
        self.demo = Demo::design();
        self.capture = sample::Capture::default();
    }

    /// Off the screen, as something else has all of it. An open drawer comes out over that, and so do a
    /// timer that is over and a low battery.
    pub(crate) fn away(&self) -> bool {
        self.stands_aside && !self.orb_taken() && !self.shows_over()
    }

    /// The app drawer or the card that asks for a password has the orb, or is about to; or the computer is
    /// shutting down, and the orb has nothing else to say.
    pub(crate) fn orb_taken(&self) -> bool {
        self.drawer.out() || self.password.out() || self.closing.out()
    }

    pub fn panel_source(&self, panel: Panel) -> Source {
        self.sources.of(panel)
    }

    pub fn control_data(&self) -> ControlData {
        self.control.clone()
    }

    pub(crate) fn ask(&mut self, request: Request) {
        self.requests.push(request);
    }

    /// An action on the sample data: logged, and told to a host that can act it out.
    pub(crate) fn sampled(&mut self, line: &str, act: system::Sampled) {
        sample::log(line);
        self.ask(Request::Sampled(act));
    }

    pub(crate) fn would(&mut self, line: &str, does: &str) {
        self.sampled(line, system::Sampled::Would(does.to_string()));
    }

    /// So many milliseconds from now.
    pub(crate) fn after(&self, ms: f64) -> Next {
        Next::At(self.now_ms + ms)
    }

    /// How much of a hold has passed: one that wasn't running at the last frame begins with this one.
    pub(crate) fn held_for(&self, was_running: bool, dt_ms: f32) -> f32 {
        if was_running { self.passed_ms.max(dt_ms) } else { dt_ms }
    }

    /// Something on show is on a timer, so frames that look still are about to change.
    pub fn waiting(&self) -> bool {
        self.agent.phase() != agent::AgentPhase::Idle
            || self.card.ask.flow != panels::agent::Flow::None
            || self.banner.arrival.is_some()
            || self.level_showing()
            || self.card.has_note()
            || self.orb_dragging()
            || self.crown_flashing()
            || self.label_waits()
            || self.orb_taken()
            || self.timer.is_running()
            || self.battery_warns().is_some()
            || self.recording.is_some()
    }

    /// Draws everything but the overlay into the HUD's base layer.
    pub fn draw(&mut self, hud: &mut HudRenderer) {
        let open = self.frame.as_ref().map_or(0.0, |frame| frame.open);
        let low = self.low_battery();
        let warn_color = self.low_color(low.unwrap_or(low_battery::Low::First));
        if let Some(frame) = self.frame.as_mut() {
            frame.warn = ((low.is_some() || !self.trouble.is_empty()) && !self.closing.ending()) as u8 as f32;
            frame.warn_color = warn_color;
        }
        self.module_slots.clear();
        hud.tray_layout.clear();
        if self.password.flown() {
            return self.draw_password_note(hud);
        }
        self.draw_closing(hud);
        if self.closing.ending() {
            return;
        }
        if self.drawer.flown() {
            self.draw_drawer(hud);
            return self.draw_dots(hud);
        }
        self.draw_card(hud, open);
        self.draw_banner(hud);
        self.draw_crown(hud);
        self.draw_level(hud);
        self.draw_dots(hud);
    }
}
