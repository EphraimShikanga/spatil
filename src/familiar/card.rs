//! Familiar's control centre: the panel stack, its surface morph and receded band, and input.

use smithay::utils::{Logical, Point};

use crate::config::parse_hex_color;
use crate::renderer::orb::{Band, Corner};
use crate::scene::animation::spring_step;
use crate::hud::canvas::Canvas;
use crate::familiar::control::ControlData;
use crate::familiar::module::ModuleId;
use crate::familiar::orb::Eased;
use crate::hud::widgets::{HitList, InputKey, InputOutcome, TextInput};
use crate::state::SpatilState;

pub const WIDTH: f32 = 380.0;
/// The card's near corner sits this far outside the orb's, so the Foot's orb is the closed orb.
pub const INSET: f32 = 12.0;
pub const RADIUS: f32 = 22.0;
const NOTE_MS: f32 = 2500.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Panel {
    Overview,
    Wifi,
    Bluetooth,
    Sound,
    Battery,
    Session,
    Capture,
    Alerts,
    Calendar,
    Windows,
    Map,
    AgentAsk,
    AgentPlan,
    AgentRun,
    /// Per-monitor brightness: routed but never pushed until that panel is built.
    Displays,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Destination {
    Alerts,
    Calendar,
    Windows,
    Map,
}

impl Destination {
    pub const ALL: [Self; 4] = [Self::Alerts, Self::Calendar, Self::Windows, Self::Map];

    pub fn label(self) -> &'static str {
        match self {
            Self::Alerts => "Alerts",
            Self::Calendar => "Calendar",
            Self::Windows => "Windows",
            Self::Map => "Map",
        }
    }

    pub fn icon(self) -> &'static str {
        match self {
            Self::Alerts => "alerts",
            Self::Calendar => "calendar",
            Self::Windows => "windows",
            Self::Map => "map",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Toggle {
    NightLight,
    KeepAwake,
    World,
    Capture,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Slider {
    Volume,
    Brightness,
    /// A per-app volume in the Sound panel (demo).
    App(usize),
}

/// Everything in the card the pointer can land on.
#[derive(Debug, Clone, PartialEq)]
pub enum Target {
    Surface,
    Tray(ModuleId),
    Destination(Destination),
    WifiChip,
    WifiText,
    BluetoothChip,
    BluetoothText,
    Battery,
    Focus,
    Toggle(Toggle),
    Slider(Slider),
    Output,
    /// The brightness row's "Built-in ›" link.
    Display,
    Settings,
    Power,
    Back,
    WifiSwitch,
    Disconnect,
    Network(String),
    Password,
    Cancel,
    Connect,
    HiddenNetwork,
    NetworkSettings,
    /// The switch or text action at the end of a PanelHead.
    HeadSwitch,
    HeadAction,
    /// A Bluetooth device's action button, by index into BlueZ's devices (the demo's under Demo).
    Bluetooth(usize),
    BluetoothSettings,
    SoundOutput(usize),
    SpatialSwitch,
    SoundInput,
    PowerMode(usize),
    CalmSwitch,
    BatteryHistory,
    SessionLock,
    SessionSleep,
    SessionRow(crate::familiar::sample::SessionAction),
    SessionCancel,
    SessionConfirm,
    PrivacyStop(usize),
    PrivacyApp(usize),
    AlertAction(usize, usize),
    AlertStack(usize),
    AlertBody(usize),
    MonthPrev,
    MonthNext,
    EventJoin(usize),
    WindowThumb(usize, usize),
    BringHere(usize),
    LoneWindow(usize),
    MapWell,
    MapZoomIn,
    MapZoomOut,
    MapCentre,
    MapView(usize),
    MapSave,
    AskSuggestion(usize),
    AskField,
    AskSend,
    PlanDoIt,
    PlanChange,
    RunStop,
    CaptureKind(usize),
    CaptureTarget(usize),
    CaptureDelay,
    CaptureCursor,
    CaptureClipboard,
    CapturePrimary,
}

#[derive(Default)]
pub struct WifiUi {
    /// The SSID whose row is open for a password.
    pub expanded: Option<String>,
    pub input: TextInput,
    pub input_focused: bool,
    pub scroll: f32,
    /// The 15s rescan while the panel is open.
    pub scan_timer: Option<smithay::reexports::calloop::RegistrationToken>,
}

pub struct CardRuntime {
    stack: Vec<Panel>,
    /// The panel whose content is on the surface (the old one until it has faded out).
    pub shown: Panel,
    content: Eased,
    height: f32,
    height_velocity: f32,
    height_from: f32,
    band: Eased,
    /// The parent's rect when it started receding, relative to the card's anchor corner.
    band_from: [f32; 4],
    rect: Option<[f32; 4]>,
    pub hits: HitList<Target>,
    pub hovered: Option<Target>,
    pub dragging: Option<Slider>,
    note: Option<(String, f32)>,
    note_alpha: Eased,
    pub wifi_switch: Eased,
    pub wifi: WifiUi,
    /// The BlueZ object path behind each drawn `Target::Bluetooth`, so a click between frames
    /// still reaches the device that was drawn, however the list has moved since.
    pub bt_drawn: std::collections::HashMap<usize, String>,
    pub night_light: bool,
    pub keep_awake: bool,
    pub switches: crate::familiar::panels::Switches,
    /// The month the Calendar shows, when moved off today's.
    pub calendar: Option<(i32, u32)>,
    pub map_pose: crate::familiar::panels::map::MapPose,
    /// A press in the Map's well: where it began, the yaw then, and whether it has moved.
    pub map_drag: Option<(f64, f32, bool)>,
    /// The Map's standing windows on screen, in draw order, for clicks.
    pub map_quads: Vec<(usize, [[f32; 2]; 4])>,
    pub ask: crate::familiar::panels::agent::AskUi,
    /// How far the card steps back under the voice flow.
    pub voice: Eased,
    /// The power key opened the Session panel, so Escape there closes the card.
    pub power_opened: bool,
}

impl Default for CardRuntime {
    fn default() -> Self {
        Self {
            stack: vec![Panel::Overview],
            shown: Panel::Overview,
            content: Eased::default(),
            height: 0.0,
            height_velocity: 0.0,
            height_from: 0.0,
            band: Eased::default(),
            band_from: [0.0; 4],
            rect: None,
            hits: HitList::default(),
            hovered: None,
            dragging: None,
            note: None,
            note_alpha: Eased::default(),
            wifi_switch: Eased::default(),
            wifi: WifiUi { input: TextInput::password(), ..WifiUi::default() },
            bt_drawn: Default::default(),
            night_light: false,
            keep_awake: false,
            switches: Default::default(),
            calendar: None,
            map_pose: Default::default(),
            map_drag: None,
            map_quads: Vec::new(),
            ask: Default::default(),
            voice: Eased::default(),
            power_opened: false,
        }
    }
}

impl CardRuntime {
    pub fn top(&self) -> Panel {
        *self.stack.last().unwrap_or(&Panel::Overview)
    }

    pub fn depth(&self) -> usize {
        self.stack.len()
    }

    pub fn push(&mut self, panel: Panel) {
        if self.top() == panel {
            return;
        }
        self.stack.push(panel);
        self.height_from = self.height;
    }

    /// Steps back one level; false when already at the root.
    pub fn back(&mut self) -> bool {
        if self.stack.len() <= 1 {
            return false;
        }
        self.stack.pop();
        self.height_from = self.height;
        self.wifi.expanded = None;
        self.wifi.input_focused = false;
        true
    }

    pub fn reset(&mut self) {
        self.stack.truncate(1);
        self.shown = Panel::Overview;
        self.band.snap(0.0);
        self.wifi.expanded = None;
        self.wifi.input_focused = false;
        self.dragging = None;
        self.power_opened = false;
    }
}

/// The card rect for a given height: anchored to the orb so the Foot's orb is the closed orb.
pub fn anchor(corner: Corner, orb: [f32; 4], height: f32) -> [f32; 4] {
    let right = matches!(corner, Corner::TopRight | Corner::BottomRight);
    let bottom = matches!(corner, Corner::BottomLeft | Corner::BottomRight);
    let x = if right { orb[0] + orb[2] + INSET - WIDTH } else { orb[0] - INSET };
    let y = if bottom { orb[1] + orb[3] + INSET - height } else { orb[1] - INSET };
    [x, y, WIDTH, height]
}

/// Wifi.spec.json's band: inset 16 a side, peeking 14px past the card's far edge, 80 tall.
pub fn band_rect(corner: Corner, card: [f32; 4]) -> [f32; 4] {
    let bottom = matches!(corner, Corner::BottomLeft | Corner::BottomRight);
    let y = if bottom { card[1] - 14.0 } else { card[1] + card[3] + 14.0 - 80.0 };
    [card[0] + 16.0, y, card[2] - 32.0, 80.0]
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

fn ease(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

pub(crate) fn inside(rect: [f32; 4], point: Point<f64, Logical>) -> bool {
    crate::hud::widgets::inside(rect, point)
}

pub(crate) fn with_alpha(mut color: [f32; 4], alpha: f32) -> [f32; 4] {
    color[3] *= alpha;
    color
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

impl SpatilState {
    pub fn card_rect(&self) -> Option<[f32; 4]> {
        self.card.rect
    }

    pub fn card_contains(&self, point: Point<f64, Logical>) -> bool {
        self.card.rect.is_some_and(|rect| inside(rect, point))
    }

    pub fn card_destination_rect(&self, dest: Destination) -> Option<[f32; 4]> {
        self.card.hits.rect_of(|t| *t == Target::Destination(dest))
    }

    pub fn card_target_rect(&self, target: &Target) -> Option<[f32; 4]> {
        self.card.hits.rect_of(|t| t == target)
    }

    /// The design's sample data in the fixture, the live services otherwise.
    pub fn control_data(&self) -> ControlData {
        match &self.fixture {
            Some(fixture) => fixture.clone(),
            None => self.live_control_data(),
        }
    }

    /// A short line above the Foot for anything not built yet.
    pub fn card_note(&mut self, name: &str) {
        self.card_message(format!("{name} isn't built yet"));
    }

    /// The same line with its own wording ("Couldn't connect to <SSID>").
    pub fn card_message(&mut self, text: impl Into<String>) {
        let text = text.into();
        tracing::info!("familiar: {text}");
        self.card.note = Some((text, 0.0));
    }

    /// The arrival banner's click: the card, opened on Alerts.
    pub fn open_alerts(&mut self) {
        self.open_orb();
        self.card_push(Panel::Alerts);
    }

    pub fn card_push(&mut self, panel: Panel) {
        if let Some(rect) = self.card.rect
            && let Some(orb) = self.orb_rect()
        {
            let orb = [orb.loc.x as f32, orb.loc.y as f32, orb.size.w as f32, orb.size.h as f32];
            let base = anchor(self.orb_corner(), orb, 0.0);
            self.card.band_from = [rect[0] - base[0], rect[1] - base[1], rect[2], rect[3]];
        }
        self.card.push(panel);
        if panel == Panel::Wifi {
            self.on_wifi_panel_opened();
        }
        if panel == Panel::Bluetooth {
            self.on_bluetooth_panel_opened();
        }
        if panel == Panel::Session {
            self.demo.confirm = None;
            self.logind_send(crate::services::logind::LogindRequest::RefreshGates);
        }
        if panel == Panel::Map {
            self.card.map_pose = Default::default();
        }
        if panel == Panel::Calendar {
            self.card.calendar = None;
            self.calendar_sync();
        }
        if panel == Panel::Alerts {
            // Opening Alerts clears the rim dot.
            self.agent.alerts = 0;
        }
    }

    /// Esc: the open password row first, then one level back, then closed.
    pub fn card_escape(&mut self) {
        if self.card.wifi.expanded.is_some() {
            self.card.wifi.expanded = None;
            self.card.wifi.input_focused = false;
        } else if self.card.power_opened && self.card.top() == Panel::Session {
            self.close_orb();
        } else if !self.card.back() {
            self.close_orb();
        }
    }

    pub fn hud_input_focused(&self) -> bool {
        self.orb_expanded()
            && match self.card.top() {
                Panel::Wifi => self.card.wifi.input_focused,
                Panel::AgentAsk => self.card.ask.focused,
                _ => false,
            }
    }

    pub fn hud_input_key(&mut self, key: InputKey) {
        if self.card.top() == Panel::AgentAsk {
            self.agent_input_key(key);
            return;
        }
        match self.card.wifi.input.key(key) {
            InputOutcome::Submit => self.wifi_connect_expanded(),
            InputOutcome::Cancel => {
                self.card.wifi.expanded = None;
                self.card.wifi.input_focused = false;
            }
            _ => {}
        }
    }

    pub fn hud_input_text(&mut self, text: &str) {
        if self.card.top() == Panel::AgentAsk {
            self.card.ask.input.insert(text);
            return;
        }
        self.card.wifi.input.insert(text);
    }

    pub fn card_hover(&mut self, point: Point<f64, Logical>) {
        self.card.hovered = if self.card_contains(point) { self.card.hits.at(point) } else { None };
        self.card.ask.hovered_suggestion = match self.card.hovered {
            Some(Target::AskSuggestion(i)) => Some(i),
            _ => None,
        };
        if let Some(slider) = self.card.dragging {
            self.slider_drag(slider, point);
        }
        if self.card.map_drag.is_some() {
            self.map_motion(point.x);
        }
    }

    /// A press inside the open card: targets answer, the rest is swallowed so the scene behind
    /// never sees a click that landed on the card. The orb keeps its own press.
    pub fn card_press(&mut self, point: Point<f64, Logical>) -> bool {
        if !self.card_contains(point) || self.orb_contains(point) {
            return false;
        }
        let Some(target) = self.card.hits.at(point) else {
            return true;
        };
        if target != Target::Password {
            self.card.wifi.input_focused = false;
        }
        match target {
            Target::Back => {
                self.card.back();
            }
            Target::Slider(slider) => {
                self.card.dragging = Some(slider);
                self.slider_drag(slider, point);
            }
            Target::WifiText => self.card_push(Panel::Wifi),
            Target::MapWell => self.map_press(point),
            other => self.card_activate_panel(other),
        }
        true
    }

    /// What a target does in the panel on top.
    pub fn card_activate_panel(&mut self, target: Target) {
        match self.card.top() {
            Panel::Bluetooth => self.bluetooth_activate(target),
            Panel::Sound => self.sound_activate(target),
            Panel::Battery => self.battery_activate(target),
            Panel::Session => self.session_activate(target),
            Panel::Capture => self.capture_activate(target),
            Panel::Alerts => self.alerts_activate(target),
            Panel::Calendar => self.calendar_activate(target),
            Panel::Windows => self.windows_activate(target),
            Panel::Map => self.map_activate(target),
            Panel::AgentAsk | Panel::AgentPlan | Panel::AgentRun => self.agent_activate(target),
            _ => self.card_activate(target),
        }
    }

    pub fn card_release(&mut self) -> bool {
        if self.card.map_drag.is_some() {
            let p = self.pointer_location;
            self.map_release(p);
            return true;
        }
        self.card.dragging.take().is_some()
    }

    pub fn card_scroll(&mut self, point: Point<f64, Logical>, notches: f32) -> bool {
        if !self.card_contains(point) {
            return false;
        }
        match self.card.hits.at(point) {
            Some(Target::Slider(slider)) => self.slider_scroll(slider, notches),
            _ if self.card.top() == Panel::Wifi => self.card.wifi.scroll -= notches * 42.0,
            _ => {}
        }
        true
    }

    /// Springs the surface toward the top panel's height and crossfades the content.
    pub fn tick_card(&mut self, dt_ms: f32, open: f32) {
        let (stiffness, damping) = (self.config.animation.spring_stiffness, self.config.animation.spring_damping);
        let dt = dt_ms / 1000.0;
        if open <= 0.002 && !self.orb_expanded() {
            self.card.reset();
        }
        let target = self.panel_height(self.card.top());
        let on = self.control_data().wifi_on;
        let card = &mut self.card;
        if open <= 0.01 || card.height <= 0.0 {
            card.height = target;
            card.height_velocity = 0.0;
            card.height_from = target;
        } else {
            let (h, v) = spring_step(card.height, card.height_velocity, target, stiffness, damping, dt);
            card.height = h;
            card.height_velocity = v;
        }
        // Old content fades out first; the new comes in once the surface is ~88% there.
        let settled = if (card.height_from - target).abs() < 0.5 {
            1.0
        } else {
            1.0 - ((card.height - target) / (card.height_from - target)).abs()
        };
        if card.shown != card.top() && card.content.value < 0.02 {
            card.shown = card.top();
        }
        let visible = card.shown == card.top() && settled >= 0.88;
        card.content.tick(visible as u8 as f32, stiffness, damping, dt);
        card.band.tick((card.depth() > 1) as u8 as f32, stiffness, damping, dt);
        card.wifi_switch.tick(on as u8 as f32, stiffness, damping, dt);
        card.switches.tick(stiffness, damping, dt);
        let voice = self.voice_in_card() && self.orb_expanded();
        self.card.voice.tick(voice as u8 as f32, stiffness, damping, dt);
        self.tick_agent_flow(dt_ms);
        let card = &mut self.card;
        if let Some((_, age)) = card.note.as_mut() {
            *age += dt_ms;
        }
        let showing = card.note.as_ref().is_some_and(|(_, age)| *age < NOTE_MS);
        card.note_alpha.tick(showing as u8 as f32, stiffness, damping, dt);
        if !showing && card.note_alpha.value < 0.01 {
            card.note = None;
        }
    }

    pub fn panel_height(&self, panel: Panel) -> f32 {
        let data = self.control_data();
        match panel {
            Panel::Overview => crate::familiar::overview::height(&data, self.privacy_rows()),
            Panel::Wifi => self.wifi_panel_height(&data),
            Panel::Bluetooth => self.bluetooth_height(),
        Panel::Sound => self.sound_height(),
            Panel::Battery => self.battery_height(),
            Panel::Session => self.session_height(),
            Panel::Capture => self.capture_height(),
            Panel::Alerts => self.alerts_height(),
            Panel::Calendar => self.calendar_height(),
            Panel::Windows => self.windows_height(),
            Panel::Map => self.map_height(),
            Panel::AgentAsk | Panel::AgentPlan | Panel::AgentRun => self.agent_panel_height(panel),
            Panel::Displays => crate::familiar::overview::height(&data, self.privacy_rows()),
        }
    }

    /// Lays out and draws the card for this frame's `open`.
    pub fn draw_card(&mut self, open: f32) {
        self.card.hits.clear();
        let Some(orb) = self.orb_rect() else {
            self.card.rect = None;
            return;
        };
        let orb = [orb.loc.x as f32, orb.loc.y as f32, orb.size.w as f32, orb.size.h as f32];
        if open <= 0.002 {
            self.card.rect = None;
            self.card.hovered = None;
            if self.hud_log.enabled {
                self.hud_log.shape("orb", "orb", orb, None, orb[2] * 0.5);
            }
            return;
        }
        let corner = self.orb_corner();
        let full = anchor(corner, orb, self.card.height.max(1.0));
        let t = ease(open);
        let face = crate::familiar::orb::face_rect(orb);
        let morph: [f32; 4] = std::array::from_fn(|i| lerp(face[i], full[i], t));
        let band = self.card_band(corner, orb, full, t);
        if let Some(frame) = self.wgpu_state.orb_frame.as_mut() {
            frame.card = morph;
            frame.card_radius = lerp(face[2] * 0.5, RADIUS, t);
            frame.blend = 96.0 * t * (1.0 - t);
            // `box-shadow: 0 24px 60px rgba(0,0,0,0.6)`
            frame.shadow = [0.6 * t, 24.0, 60.0];
            frame.band = band;
        }
        self.card.rect = Some(morph);
        self.card.hits.push(Target::Surface, morph);

        let alpha = ease((t - 0.88) / 0.12) * self.card.content.value.clamp(0.0, 1.0);
        let data = self.control_data();
        let mut canvas = Canvas::new(&self.config.shell.font, self.hud_log.enabled);
        canvas.alpha = alpha;
        if alpha > 0.01 {
            match self.card.shown {
                Panel::Overview => self.draw_overview(&mut canvas, full, corner, &data),
                Panel::Wifi => self.draw_wifi_panel(&mut canvas, full, corner, &data),
                Panel::Bluetooth => self.draw_bluetooth(&mut canvas, full, corner),
                Panel::Sound => self.draw_sound(&mut canvas, full, corner),
                Panel::Battery => self.draw_battery(&mut canvas, full, corner),
                Panel::Session => self.draw_session(&mut canvas, full, corner),
                Panel::Capture => self.draw_capture(&mut canvas, full, corner),
                Panel::Alerts => self.draw_alerts(&mut canvas, full, corner),
                Panel::Calendar => self.draw_calendar(&mut canvas, full, corner),
                Panel::Windows => self.draw_windows(&mut canvas, full, corner),
                Panel::Map => self.draw_map(&mut canvas, full, corner),
                Panel::AgentAsk | Panel::AgentPlan | Panel::AgentRun => {
                    let shown = self.card.shown;
                    self.draw_agent_panel(&mut canvas, full, corner, shown)
                }
                Panel::Displays => {}
            }
            if self.card.voice.value > 0.002 {
                let amount = self.card.voice.value.clamp(0.0, 1.0);
                self.draw_voice_dim(&mut canvas, full, corner, amount);
                let bottom = matches!(corner, Corner::BottomLeft | Corner::BottomRight);
                let foot_top = if bottom { full[1] + full[3] - 12.0 - 56.0 } else { full[1] + 12.0 };
                if self.voice_in_card() {
                    self.draw_voice_foot(&mut canvas, full[0], foot_top, corner);
                }
            }
        }
        self.draw_note(&mut canvas, full, corner, t);
        self.commit_canvas(canvas);
        if self.hud_log.enabled {
            self.log_card_surface(full);
        }
    }

    fn log_card_surface(&mut self, card: [f32; 4]) {
        self.hud_log.shape("card.surface", "plate", card, Some(parse_hex_color("#171B22")), RADIUS);
        if let Some(frame) = self.wgpu_state.orb_frame.as_ref()
            && frame.band.alpha > 0.5
        {
            let (rect, fill) = (frame.band.rect, frame.band.fill);
            self.hud_log.shape("band", "plate", rect, Some(fill), 22.0);
        }
        if let Some(orb) = self.orb_rect() {
            let r = [orb.loc.x as f32, orb.loc.y as f32, orb.size.w as f32, orb.size.h as f32];
            self.hud_log.shape("orb", "orb", r, None, r[2] * 0.5);
            self.hud_log.shape("orb.hit", "hit", r, None, 0.0);
        }
    }

    /// The parent recedes from its own rect into the band, darkening to `#12151A`.
    fn card_band(&self, corner: Corner, orb: [f32; 4], card: [f32; 4], open: f32) -> Band {
        let t = ease(self.card.band.value);
        if t <= 0.002 {
            return Band::default();
        }
        let base = anchor(corner, orb, 0.0);
        let from = self.card.band_from;
        let from = [base[0] + from[0], base[1] + from[1], from[2], from[3]];
        let to = band_rect(corner, card);
        let rect = std::array::from_fn(|i| lerp(from[i], to[i], t));
        let fill = crate::hud::widgets::mix(parse_hex_color("#171B22"), parse_hex_color("#12151A"), t);
        let highlight = crate::hud::widgets::mix(
            parse_hex_color("#25292F"),
            crate::hud::widgets::over("#FFFFFF", 0.04, "#12151A"),
            t,
        );
        Band { rect, alpha: open * t.min(1.0), fill, highlight }
    }

    /// "<Name> isn't built yet": 12/400 `#9AA3AF`, no plate, in the gap above the Foot.
    fn draw_note(&mut self, c: &mut Canvas, card: [f32; 4], corner: Corner, open: f32) {
        let Some((text, _)) = self.card.note.clone() else {
            return;
        };
        let bottom = matches!(corner, Corner::BottomLeft | Corner::BottomRight);
        let gap = if bottom { card[1] + card[3] - 12.0 - 56.0 - 14.0 } else { card[1] + 12.0 + 56.0 };
        let (h, _) = crate::hud::text::css_box(&c.font, 12.0, 400);
        let saved = c.alpha;
        c.alpha = self.card.note_alpha.value.clamp(0.0, 1.0) * ease((open - 0.88) / 0.12);
        c.text("note", &text, card[0] + 16.0, gap + (14.0 - h) * 0.5, 12.0, 400, 0.0, parse_hex_color("#9AA3AF"));
        c.alpha = saved;
    }

    pub fn card_report(&self) -> serde_json::Value {
        serde_json::json!({
            "rect": self.card.rect,
            "stack": self.card.stack.iter().map(|p| format!("{p:?}")).collect::<Vec<_>>(),
            "shown": format!("{:?}", self.card.shown),
            "hovered": self.card.hovered.as_ref().map(|t| format!("{t:?}")),
            "note": self.card.note.as_ref().map(|(t, _)| t.clone()),
            "wifi_expanded": self.card.wifi.expanded,
            "input_focused": self.card.wifi.input_focused,
            "keep_awake": self.card.keep_awake,
            "night_light": self.card.night_light,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ORB: [f32; 4] = [360.0, 740.0, 56.0, 56.0];

    #[test]
    fn the_card_lands_where_the_design_puts_it() {
        let card = anchor(Corner::BottomRight, ORB, 509.0);
        assert_eq!(card, [48.0, 299.0, 380.0, 509.0], "Main.spec.json's card");
        let wifi = anchor(Corner::BottomRight, ORB, 579.0);
        assert_eq!(band_rect(Corner::BottomRight, wifi), [64.0, 215.0, 348.0, 80.0], "Wifi.spec.json's band");
    }

    #[test]
    fn on_top_corners_the_band_peeks_past_the_bottom() {
        let orb = [24.0, 24.0, 56.0, 56.0];
        let card = anchor(Corner::TopLeft, orb, 579.0);
        assert_eq!(card[1], 12.0);
        let band = band_rect(Corner::TopLeft, card);
        assert_eq!(band[1] + band[3], card[1] + card[3] + 14.0);
    }

    #[test]
    fn the_stack_pushes_backs_and_resets() {
        let mut card = CardRuntime::default();
        assert_eq!(card.top(), Panel::Overview);
        assert!(!card.back(), "the root has no level above it");
        card.push(Panel::Wifi);
        card.push(Panel::Wifi);
        assert_eq!(card.depth(), 2, "pushing the open panel again is a no-op");
        card.wifi.expanded = Some("HomeNet-5G".into());
        assert!(card.back());
        assert_eq!(card.top(), Panel::Overview);
        assert!(card.wifi.expanded.is_none(), "going back closes an open row");
        card.push(Panel::Wifi);
        card.reset();
        assert_eq!((card.depth(), card.shown), (1, Panel::Overview), "closing returns to the overview");
    }
}
