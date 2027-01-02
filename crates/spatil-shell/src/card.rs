//! The control centre: the panel stack, its surface morph and receded band, and input.

use crate::geom::Point;
use spatil_config::Corner;
use spatil_hud::canvas::Canvas;
use spatil_hud::motion::{Eased, spring_to};
use spatil_hud::tone::Tone;
use spatil_hud::widgets::{HitList, InputKey, InputOutcome, TextInput, inside};

use spatil_hud::orb::Band;
use crate::system::Request;
use spatil_hud::render::HudRenderer;
use spatil_hud::size::{corner, pad, text};
use spatil_hud::time::curve::smooth;
use crate::module::ModuleId;
use crate::keys::CardKeys;
use crate::scroll::Scroll;
use crate::{Next, Shell};

pub const WIDTH: f32 = 380.0;
/// The card's near corner sits this far outside the orb's, so the Foot's orb is the closed orb.
pub const INSET: f32 = 12.0;
pub const RADIUS: f32 = corner::CARD;
const NOTE_MS: f32 = 2500.0;
/// A height this close to its end looks the same as there.
const UNSEEN_PX: f32 = 0.05;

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
    /// The Displays panel's chosen screen.
    Display,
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
    Apps,
    Power,
    /// The date beside the orb, which opens the Calendar too.
    Date,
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
    /// Mutes and unmutes the sound.
    Speaker,
    Microphone,
    PowerMode(usize),
    SessionLock,
    SessionSleep,
    SessionRow(crate::sample::SessionAction),
    SessionCancel,
    SessionConfirm,
    PrivacyStop(usize),
    RecordingStop,
    PrivacyApp(usize),
    TimerStop,
    AlertAction(usize, usize),
    AlertStack(usize),
    AlertBody(usize),
    MonthPrev,
    MonthNext,
    CalendarDay(crate::system::Date),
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
    CaptureSound(usize),
    CapturePrimary,
    DisplaySlab(usize),
    /// The orb's dot on its slab.
    DisplayDot,
    DisplayScale(usize),
    DisplayModel(usize),
    /// How far a panel that doesn't fit is scrolled.
    ScrollBar,
}

#[derive(Default)]
pub struct WifiUi {
    /// The SSID whose row is open for a password.
    pub expanded: Option<String>,
    pub input: TextInput,
    pub input_focused: bool,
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
    pub(crate) rect: Option<[f32; 4]>,
    pub hits: HitList<Target>,
    pub hovered: Option<Target>,
    /// What the button went down on, until it comes up.
    pub(crate) held: Option<Target>,
    pub dragging: Option<Slider>,
    /// The lowest the volume was in this drag; going up from there unmutes.
    pub(crate) drag_low: f32,
    note: Option<(String, f32)>,
    note_alpha: Eased,
    pub wifi_switch: Eased,
    pub wifi: WifiUi,
    /// The device behind each drawn `Target::Bluetooth`, so a click between frames
    /// still reaches the device that was drawn, however the list has moved since.
    pub bt_drawn: std::collections::HashMap<usize, String>,
    pub night_light: bool,
    pub keep_awake: bool,
    pub switches: spatil_hud::widgets::Switches,
    /// The month the Calendar shows, when moved off today's.
    pub calendar: Option<(i32, u32)>,
    /// The day whose events are listed, in place of what comes next.
    pub calendar_day: Option<crate::system::Date>,
    pub map_pose: crate::panels::map::MapPose,
    /// A press in the Map's well: where it began, the yaw then, and whether it has moved.
    pub map_drag: Option<(f64, f32, bool)>,
    /// The Map's standing windows on screen, in draw order, for clicks.
    pub map_quads: Vec<(usize, [[f32; 2]; 4])>,
    pub ask: crate::panels::agent::AskUi,
    /// How far the card steps back under the voice flow.
    pub voice: Eased,
    /// The power key opened the Session panel, so Escape there closes the card.
    pub power_opened: bool,
    pub displays: crate::panels::displays::DisplaysUi,
    pub(crate) keys: CardKeys,
    pub(crate) scroll: Scroll,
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
            held: None,
            dragging: None,
            drag_low: 0.0,
            note: None,
            note_alpha: Eased::default(),
            wifi_switch: Eased::default(),
            wifi: WifiUi { input: TextInput::password(), ..WifiUi::default() },
            bt_drawn: Default::default(),
            night_light: false,
            keep_awake: false,
            switches: Default::default(),
            calendar: None,
            calendar_day: None,
            map_pose: Default::default(),
            map_drag: None,
            map_quads: Vec::new(),
            ask: Default::default(),
            voice: Eased::default(),
            power_opened: false,
            displays: Default::default(),
            keys: CardKeys::default(),
            scroll: Scroll::default(),
        }
    }
}

impl CardRuntime {
    pub fn top(&self) -> Panel {
        *self.stack.last().unwrap_or(&Panel::Overview)
    }

    /// `panel` is on the surface, or about to be.
    pub fn shows(&self, panel: Panel) -> bool {
        self.top() == panel || self.shown == panel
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
        self.displays.held = None;
        self.height_from = self.height;
        self.wifi.expanded = None;
        self.wifi.input_focused = false;
        true
    }

    pub fn has_note(&self) -> bool {
        self.note.is_some()
    }

    pub fn reset(&mut self) {
        self.stack.truncate(1);
        self.shown = Panel::Overview;
        self.band.snap(0.0);
        self.wifi.expanded = None;
        self.wifi.input_focused = false;
        (self.dragging, self.held) = (None, None);
        self.power_opened = false;
        self.displays.drag = None;
        self.displays.held = None;
        self.scroll.reset();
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

/// The parent panel's band: inset 16 a side, peeking 14px past the card's far edge, 80 tall.
pub fn band_rect(corner: Corner, card: [f32; 4]) -> [f32; 4] {
    let bottom = matches!(corner, Corner::BottomLeft | Corner::BottomRight);
    let y = if bottom { card[1] - 14.0 } else { card[1] + card[3] + 14.0 - 80.0 };
    [card[0] + pad::CARD, y, card[2] - 32.0, 80.0]
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// Pressed, and not dragged or typed in.
fn presses(target: &Target) -> bool {
    !matches!(
        target,
        Target::Surface | Target::ScrollBar | Target::Slider(_) | Target::MapWell | Target::DisplaySlab(_) | Target::DisplayDot | Target::AskField | Target::Password
    )
}

impl Shell {
    /// Hands a canvas to this frame's HUD base layer, uploading icons new to this scale.
    pub fn commit_canvas(&mut self, hud: &mut HudRenderer, canvas: Canvas) {
        self.caret = canvas.caret.or(self.caret);
        spatil_hud::canvas::commit(hud, &mut self.hud_log, canvas);
    }

    pub fn card_rect(&self) -> Option<[f32; 4]> {
        self.card.rect
    }

    pub fn card_contains(&self, point: Point) -> bool {
        self.card.rect.is_some_and(|rect| inside(rect, point))
    }

    pub fn card_destination_rect(&self, dest: Destination) -> Option<[f32; 4]> {
        self.card.hits.rect_of(|t| *t == Target::Destination(dest))
    }

    pub fn card_target_rect(&self, target: &Target) -> Option<[f32; 4]> {
        self.card.hits.rect_of(|t| t == target)
    }

    /// A short line above the Foot for anything not built yet.
    pub fn card_note(&mut self, name: &str) {
        self.card_message(format!("{name} isn't built yet"));
    }

    /// The same line with its own wording ("Couldn't connect to <SSID>").
    pub fn card_message(&mut self, text: impl Into<String>) {
        let text = text.into();
        tracing::info!("shell: {text}");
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
            let orb = orb.to_f32();
            let base = anchor(self.orb_corner(), orb, 0.0);
            self.card.band_from = [rect[0] - base[0], rect[1] - base[1], rect[2], rect[3]];
        }
        self.card.push(panel);
        self.card.displays.held = None;
        if panel == Panel::Session {
            self.demo.confirm = None;
        }
        if panel == Panel::Map {
            self.card.map_pose = Default::default();
        }
        if panel == Panel::Calendar {
            (self.card.calendar, self.card.calendar_day) = (None, None);
        }
        if panel == Panel::Displays {
            self.card.displays.selected = None;
        }
        self.ask(Request::PanelOpened(panel));
        if panel == Panel::Alerts {
            // Opening Alerts clears the rim dot.
            self.agent.alerts = 0;
        }
    }

    /// Esc: what the keys hold first, the open password row, then one level back, then closed.
    pub fn card_escape(&mut self) {
        if self.card.displays.held.take().is_some() {
            return;
        }
        self.forget_waiting_keys();
        if self.card.wifi.expanded.is_some() {
            self.wifi_fold();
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

    /// Where you type into one of the shell's own fields.
    pub fn typing_at(&self) -> Option<[f32; 4]> {
        // The whole field for a password: its caret would tell how long that is.
        if self.password.is_open() {
            return self.password_field();
        }
        if self.wifi_password_focused() {
            return self.card_target_rect(&Target::Password);
        }
        if self.panel_has_keys() && !self.hud_input_focused() {
            return self.keys_place();
        }
        self.caret.filter(|_| self.drawer.is_open() || self.hud_input_focused())
    }

    pub fn hud_input_key(&mut self, key: InputKey) {
        if self.card.top() == Panel::AgentAsk {
            self.agent_input_key(key);
            return;
        }
        match self.card.wifi.input.key(key) {
            InputOutcome::Submit => self.wifi_connect_expanded(),
            InputOutcome::Cancel => self.wifi_fold(),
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

    pub fn card_hover(&mut self, point: Point) {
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
        if self.card.displays.drag.is_some() {
            self.displays_motion(point);
        }
        self.drag_scroll(point);
    }

    /// A press inside the open card: targets answer, the rest is swallowed so the scene behind
    /// never sees a click that landed on the card. The orb keeps its own press.
    pub fn card_press(&mut self, point: Point) -> bool {
        if !self.card_contains(point) || self.orb_contains(point) {
            return false;
        }
        let Some(target) = self.card.hits.at(point) else {
            return true;
        };
        if target != Target::Password {
            self.card.wifi.input_focused = false;
        }
        // The keys go on from what was clicked.
        self.jump_to(target.clone());
        self.card.held = Some(target.clone()).filter(presses);
        match target {
            Target::Back => {
                self.card.back();
            }
            Target::Slider(slider) => {
                self.card.dragging = Some(slider);
                self.slider_grab(slider, point);
                self.slider_drag(slider, point);
            }
            Target::WifiText => self.card_push(Panel::Wifi),
            Target::Surface | Target::ScrollBar => self.grab_scroll(point, target == Target::ScrollBar),
            Target::MapWell => self.map_press(point),
            Target::DisplaySlab(_) | Target::DisplayDot => self.displays_press(&target, point),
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
            Panel::Displays => self.displays_activate(target),
            Panel::AgentAsk | Panel::AgentPlan | Panel::AgentRun => self.agent_activate(target),
            _ => self.card_activate(target),
        }
    }

    /// The button went down on something of the card that answers elsewhere.
    pub fn card_holds(&mut self, point: Point) {
        self.card.held = self.card.hits.at(point).filter(|target| self.card_contains(point) && presses(target));
    }

    /// A button came up, wherever that was. True: something was held.
    pub fn let_go(&mut self) -> bool {
        self.card.held.take().is_some() | self.crown.held.take().is_some()
    }

    pub fn card_release(&mut self) -> bool {
        if self.card.map_drag.is_some() {
            let p = self.pointer;
            self.map_release(p);
            return true;
        }
        if self.displays_release() {
            return true;
        }
        self.card.scroll.let_go() | self.card.dragging.take().is_some()
    }

    pub fn card_scroll(&mut self, point: Point, notches: f32) -> bool {
        if !self.card_contains(point) {
            return false;
        }
        let slider = match self.card.hits.at(point) {
            Some(Target::Slider(slider)) => Some(slider),
            _ => None,
        };
        if !self.wheel_scroll(notches, slider.is_some())
            && let Some(slider) = slider
        {
            self.slider_scroll(slider, notches);
        }
        true
    }

    /// Springs the surface toward the top panel's height and crossfades the content.
    pub(crate) fn tick_card(&mut self, dt_ms: f32, open: f32) -> Next {
        let (stiffness, damping) = (self.theme.stiffness, self.theme.damping);
        let dt = dt_ms / 1000.0;
        if open <= 0.002 && !self.orb_expanded() {
            self.card.reset();
        }
        let target = self.panel_height(self.card.top());
        let on = self.control_data().wifi_on;
        let mut moves = false;
        let card = &mut self.card;
        if open <= 0.01 || card.height <= 0.0 {
            card.height = target;
            card.height_velocity = 0.0;
            card.height_from = target;
        } else {
            (card.height, card.height_velocity, moves) = spring_to(card.height, card.height_velocity, target, stiffness, damping, dt, UNSEEN_PX);
        }
        // Old content fades out first; the new comes in once the surface is ~88% there.
        let settled = if (card.height_from - target).abs() < 0.5 {
            1.0
        } else {
            1.0 - ((card.height - target) / (card.height_from - target)).abs()
        };
        if card.shown != card.top() && card.content.value < 0.02 {
            card.shown = card.top();
            card.scroll.reset();
        }
        let visible = card.shown == card.top() && settled >= 0.88;
        moves |= card.content.tick(visible as u8 as f32, stiffness, damping, dt);
        moves |= card.band.tick((card.depth() > 1) as u8 as f32, stiffness, damping, dt);
        moves |= card.wifi_switch.tick(on as u8 as f32, stiffness, damping, dt);
        moves |= card.switches.tick(stiffness, damping, dt);
        let voice = self.voice_in_card() && self.orb_expanded();
        moves |= self.card.voice.tick(voice as u8 as f32, stiffness, damping, dt);
        moves |= self.tick_agent_flow(dt_ms);
        moves |= self.tick_scroll(dt);
        moves |= self.tick_keys(dt_ms);
        let passed = self.held_for(self.card.note.as_ref().is_some_and(|(_, age)| *age > 0.0), dt_ms);
        let card = &mut self.card;
        if let Some((_, age)) = card.note.as_mut() {
            *age += passed;
        }
        let left = card.note.as_ref().map(|(_, age)| NOTE_MS - age).filter(|left| *left > 0.0);
        let showing = left.is_some();
        moves |= card.note_alpha.tick(showing as u8 as f32, stiffness, damping, dt);
        if !showing && card.note_alpha.value < 0.01 {
            card.note = None;
        }
        Next::moving(moves).or(Next::at(left.map(|left| self.now_ms + f64::from(left))))
    }

    /// How tall a panel is with everything in sight.
    pub(crate) fn panel_length(&self, panel: Panel) -> f32 {
        let data = self.control_data();
        match panel {
            Panel::Overview => crate::overview::height(&data, self.sign_rows().len()),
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
            Panel::Displays => self.displays_height(),
        }
    }

    /// Lays out and draws the card for this frame's `open`.
    pub fn draw_card(&mut self, hud: &mut HudRenderer, open: f32) {
        self.card.hits.clear();
        let Some(orb) = self.orb_rect() else {
            self.card.rect = None;
            return;
        };
        let orb = orb.to_f32();
        if open <= 0.002 {
            self.card.rect = None;
            self.card.hovered = None;
            if self.hud_log.enabled() {
                self.hud_log.shape("orb", "orb", orb, None, orb[2] * 0.5);
            }
            return;
        }
        let corner = self.orb_corner();
        let full = anchor(corner, orb, self.card.height.max(1.0));
        let t = smooth(open);
        let face = crate::orb::face_rect(orb);
        let morph: [f32; 4] = std::array::from_fn(|i| lerp(face[i], full[i], t));
        let band = self.card_band(corner, orb, full, t);
        if let Some(frame) = self.frame.as_mut() {
            frame.card = morph;
            frame.card_radius = lerp(face[2] * 0.5, RADIUS, t);
            frame.blend = 96.0 * t * (1.0 - t);
            // `box-shadow: 0 24px 60px rgba(0,0,0,0.6)`
            frame.shadow = [0.6 * t, 24.0, 60.0];
            frame.band = band;
        }
        self.card.rect = Some(morph);
        self.card.hits.push(Target::Surface, morph);

        let alpha = smooth((t - 0.88) / 0.12) * self.card.content.value.clamp(0.0, 1.0);
        let mut canvas = Canvas::new(&self.theme.font, self.hud_log.enabled());
        canvas.alpha = alpha;
        if alpha > 0.01 {
            if let Some(under) = self.draw_inside(&mut canvas, full, corner) {
                self.commit_canvas(hud, under);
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
        self.commit_canvas(hud, canvas);
        if self.hud_log.enabled() {
            self.log_card_surface(full);
        }
    }

    /// The panel, and the ring of the keys on it. Of one that scrolls, what lies under `c` comes back.
    pub(crate) fn draw_inside(&mut self, c: &mut Canvas, full: [f32; 4], corner: Corner) -> Option<Canvas> {
        let data = self.control_data();
        let passes = self.card_passes(corner, full);
        let Some(scrolls) = passes.last() else {
            self.card.scroll.top = full[1];
            self.draw_shown(c, full, corner, &data);
            c.layer();
            self.settle_keys(c, &[], full[1]);
            return None;
        };
        for pass in &passes {
            self.begin_pass(c, pass);
            let whole = [full[0], pass.top, full[2], full[3] + self.panel_length(self.card.shown) - self.panel_height(self.card.shown)];
            self.draw_shown(c, whole, corner, &data);
        }
        // What is drawn over it needs a canvas of its own: pixmaps are the last of theirs.
        let mut over = Canvas::new(&self.theme.font, self.hud_log.enabled());
        over.alpha = c.alpha;
        c.cut(Some(scrolls.sight));
        let under = std::mem::replace(c, over);
        c.layer();
        self.card.hits.cut(None);
        self.settle_keys(c, &passes, full[1]);
        c.layer();
        self.draw_scroll(c, scrolls.sight, full);
        Some(under)
    }

    fn draw_shown(&mut self, c: &mut Canvas, card: [f32; 4], corner: Corner, data: &crate::control::ControlData) {
        self.draw_panel(c, card, corner, data);
        let held = self.card.held.as_ref().filter(|held| self.hovering(held));
        self.card.hits.held(c, held);
    }

    fn draw_panel(&mut self, c: &mut Canvas, card: [f32; 4], corner: Corner, data: &crate::control::ControlData) {
        match self.card.shown {
            Panel::Overview => self.draw_overview(c, card, corner, data),
            Panel::Wifi => self.draw_wifi_panel(c, card, corner, data),
            Panel::Bluetooth => self.draw_bluetooth(c, card, corner),
            Panel::Sound => self.draw_sound(c, card, corner),
            Panel::Battery => self.draw_battery(c, card, corner),
            Panel::Session => self.draw_session(c, card, corner),
            Panel::Capture => self.draw_capture(c, card, corner),
            Panel::Alerts => self.draw_alerts(c, card, corner),
            Panel::Calendar => self.draw_calendar(c, card, corner),
            Panel::Windows => self.draw_windows(c, card, corner),
            Panel::Map => self.draw_map(c, card, corner),
            Panel::AgentAsk | Panel::AgentPlan | Panel::AgentRun => self.draw_agent_panel(c, card, corner, self.card.shown),
            Panel::Displays => self.draw_displays(c, card, corner),
        }
    }

    fn log_card_surface(&mut self, card: [f32; 4]) {
        self.hud_log.shape("card.surface", "plate", card, Some(Tone::Card.rgba()), RADIUS);
        if let Some(frame) = self.frame.as_ref()
            && frame.band.alpha > 0.5
        {
            let (rect, fill) = (frame.band.rect, frame.band.fill);
            self.hud_log.shape("band", "plate", rect, Some(fill), 22.0);
        }
        if let Some(orb) = self.orb_rect() {
            let r = orb.to_f32();
            self.hud_log.shape("orb", "orb", r, None, r[2] * 0.5);
            self.hud_log.shape("orb.hit", "hit", r, None, 0.0);
        }
    }

    /// The parent recedes from its own rect into the band, darkening on the way.
    fn card_band(&self, corner: Corner, orb: [f32; 4], card: [f32; 4], open: f32) -> Band {
        let t = smooth(self.card.band.value);
        if t <= 0.002 {
            return Band::default();
        }
        let base = anchor(corner, orb, 0.0);
        let from = self.card.band_from;
        let from = [base[0] + from[0], base[1] + from[1], from[2], from[3]];
        let to = band_rect(corner, card);
        let rect = std::array::from_fn(|i| lerp(from[i], to[i], t));
        let fill = spatil_hud::widgets::mix(Tone::Card.rgba(), Tone::Band.rgba(), t);
        let highlight = spatil_hud::widgets::mix(
            Tone::CardLine.rgba(),
            spatil_hud::widgets::over(Tone::White, 0.04, Tone::Band),
            t,
        );
        Band { rect, alpha: open * t.min(1.0), fill, highlight }
    }

    /// "<Name> isn't built yet": quiet words without a plate, in the gap above the Foot.
    fn draw_note(&mut self, c: &mut Canvas, card: [f32; 4], corner: Corner, open: f32) {
        let Some((text, _)) = self.card.note.clone() else {
            return;
        };
        let bottom = matches!(corner, Corner::BottomLeft | Corner::BottomRight);
        let gap = if bottom { card[1] + card[3] - 12.0 - 56.0 - 14.0 } else { card[1] + 12.0 + 56.0 };
        let (h, _) = spatil_hud::text::css_box(&c.font, text::SMALL, 400);
        let saved = c.alpha;
        c.alpha = self.card.note_alpha.value.clamp(0.0, 1.0) * smooth((open - 0.88) / 0.12);
        c.text("note", &text, card[0] + pad::CARD, gap + (14.0 - h) * 0.5, text::SMALL, 400, 0.0, Tone::Quiet.rgba());
        c.alpha = saved;
    }

    pub fn card_report(&self) -> serde_json::Value {
        serde_json::json!({
            "rect": self.card.rect,
            "stack": self.card.stack.iter().map(|p| format!("{p:?}")).collect::<Vec<_>>(),
            "shown": format!("{:?}", self.card.shown),
            "hovered": self.card.hovered.as_ref().map(|t| format!("{t:?}")),
            "scroll": self.scroll_report(),
            "keys": self.keys_report(),
            "note": self.card.note.as_ref().map(|(t, _)| t.clone()),
            "wifi_expanded": self.card.wifi.expanded,
            "input_focused": self.card.wifi.input_focused,
            "speaker": {
                "at": self.card_target_rect(&Target::Speaker),
                "slider": self.card_target_rect(&Target::Slider(Slider::Volume)),
                "icon": crate::level::speaker(self.control.volume, self.control.muted),
                "volume": self.control.volume,
                "muted": self.control.muted,
            },
            "microphone": { "at": self.card_target_rect(&Target::Microphone), "muted": self.control.mic_muted },
            "keep_awake": self.card.keep_awake,
            "night_light": self.card.night_light,
        })
    }
}

#[cfg(test)]
#[path = "tests/card.rs"]
mod tests;
