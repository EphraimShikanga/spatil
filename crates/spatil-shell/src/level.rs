//! Level: the orb's on-screen display for volume, brightness, the microphone and the layout.

use spatil_config::Corner;
use spatil_hud::canvas::Canvas;
use spatil_hud::motion::Eased;
use spatil_hud::motion::{EASE, Tween};

use crate::agent::{AgentPhase, MARKS};
use crate::{Next, Shell};
use spatil_hud::render::HudRenderer;
use spatil_hud::tone::Tone;
use spatil_hud::size::text;

const STRIP_W: f32 = 228.0;
const STRIP_H: f32 = 44.0;
const ICON: f32 = 18.0;
const GAP: f32 = 10.0;
const VALUE_BOX: f32 = 36.0;
/// How long the strip stays out after the last change.
pub const LEVEL_HOLD_MS: f32 = 1500.0;
/// The crown strip's `transition: width .38s cubic-bezier(.2,.9,.25,1), opacity .18s`.
const STRIP_MS: f32 = 380.0;
const STRIP_CURVE: [f32; 4] = [0.2, 0.9, 0.25, 1.0];
const STRIP_FADE_MS: f32 = 180.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LevelKind {
    Volume,
    Brightness,
    Mic,
    Layout,
    /// The idle dim's countdown.
    Idle,
}

impl LevelKind {
    pub fn parse(name: &str) -> Option<Self> {
        match name.trim().to_ascii_lowercase().as_str() {
            "volume" => Some(Self::Volume),
            "brightness" => Some(Self::Brightness),
            "mic" | "microphone" => Some(Self::Mic),
            "layout" | "keyboard" => Some(Self::Layout),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Volume => "volume",
            Self::Brightness => "brightness",
            Self::Mic => "mic",
            Self::Layout => "layout",
            Self::Idle => "idle",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum LevelValue {
    Percent(u32),
    Muted,
    Code(String),
    /// m:ss, in tabular figures.
    Countdown(String),
    None,
}

impl LevelValue {
    pub fn text(&self) -> String {
        match self {
            Self::Percent(p) => format!("{p}%"),
            Self::Muted => "Muted".to_string(),
            Self::Code(code) | Self::Countdown(code) => code.clone(),
            Self::None => String::new(),
        }
    }
}

/// What the strip says, and the level the dial shows (`None` leaves the dial to the time).
#[derive(Debug, Clone, PartialEq)]
pub struct LevelContent {
    pub icon: &'static str,
    pub title: String,
    pub device: String,
    pub value: LevelValue,
    pub dial: Option<f32>,
    pub muted: bool,
}

/// The integer percentage the strip shows for a 0..1 level.
pub fn percent(level: f32) -> u32 {
    (level.clamp(0.0, 1.0) * 100.0).round() as u32
}

/// The speaker, with as many waves as it is loud.
pub fn speaker(level: f32, muted: bool) -> &'static str {
    match percent(level) {
        _ if muted => "level-muted",
        0 => "volume-none",
        1..=50 => "volume",
        _ => "volume-full",
    }
}

pub fn microphone(muted: bool) -> &'static str {
    if muted { "level-mic-off" } else { "mic" }
}

pub fn volume_content(level: f32, muted: bool, device: &str) -> LevelContent {
    LevelContent {
        icon: speaker(level, muted),
        title: "Volume".to_string(),
        device: device.to_string(),
        value: if muted { LevelValue::Muted } else { LevelValue::Percent(percent(level)) },
        dial: Some(level.clamp(0.0, 1.0)),
        muted,
    }
}

pub fn brightness_content(level: f32, device: &str) -> LevelContent {
    LevelContent {
        icon: "brightness",
        title: "Brightness".to_string(),
        device: device.to_string(),
        value: LevelValue::Percent(percent(level)),
        dial: Some(level.clamp(0.0, 1.0)),
        muted: false,
    }
}

pub fn mic_content(muted: bool, device: &str) -> LevelContent {
    LevelContent {
        icon: microphone(muted),
        title: if muted { "Microphone off" } else { "Microphone on" }.to_string(),
        device: device.to_string(),
        value: LevelValue::None,
        dial: None,
        muted,
    }
}

pub fn layout_content(name: &str, code: &str) -> LevelContent {
    LevelContent {
        icon: "level-keyboard",
        title: "Keyboard".to_string(),
        device: name.to_string(),
        value: LevelValue::Code(code.to_string()),
        dial: None,
        muted: false,
    }
}

/// The short code for layout `index` of an xkb layout list (`"us,fr"`): uppercase, at most 3
/// letters. With no entry for it (an empty list), the letters come from the xkb `name`.
pub fn layout_code(layouts: &str, index: usize, name: &str) -> String {
    let code = |text: &str| text.chars().filter(|c| c.is_ascii_alphabetic()).take(3).collect::<String>().to_ascii_uppercase();
    match code(layouts.split(',').nth(index).unwrap_or("")) {
        listed if !listed.is_empty() => listed,
        _ => code(name),
    }
}

/// Lit opacity of each mark, indexed from twelve o'clock: the mark at i o'clock gets
/// clamp(12·level − (i − 1), 0, 1), so the level fills clockwise from one and twelve is 100%.
pub fn level_marks(level: f32) -> [f32; MARKS] {
    std::array::from_fn(|k| {
        let i = if k == 0 { 12 } else { k } as f32;
        (level * 12.0 - (i - 1.0)).clamp(0.0, 1.0)
    })
}

/// What a show does to the strip.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Show {
    First,
    Update,
    Swap,
}

/// Which kind is showing and for how much longer.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct LevelTimer {
    kind: Option<LevelKind>,
    left_ms: f32,
    /// It has been on show for a frame.
    runs: bool,
}

impl LevelTimer {
    pub fn show(&mut self, kind: LevelKind) -> Show {
        let change = match self.kind {
            None => Show::First,
            Some(k) if k == kind => Show::Update,
            Some(_) => Show::Swap,
        };
        self.kind = Some(kind);
        (self.left_ms, self.runs) = (LEVEL_HOLD_MS, false);
        change
    }

    pub fn tick(&mut self, dt_ms: f32) {
        if self.kind.is_none() {
            return;
        }
        (self.left_ms, self.runs) = (self.left_ms - dt_ms, true);
        if self.left_ms <= 0.0 {
            self.hide();
        }
    }

    pub fn hide(&mut self) {
        self.kind = None;
        (self.left_ms, self.runs) = (0.0, false);
    }

    pub fn kind(&self) -> Option<LevelKind> {
        self.kind
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LevelGeometry {
    pub strip: [f32; 4],
    /// The strip's fixed end, at the orb; it grows away from here.
    pub anchor: f32,
    pub grows_left: bool,
    /// The content box's left and right edges.
    pub content: [f32; 2],
    pub cy: f32,
    pub in_card: bool,
}

/// Closed: 228 wide from the orb's centre, content inset 16 at the far end and 36 at the orb's.
/// Card open: the crown's span over the foot (card + 12 to orb + 6), insets 14 and 24.
pub fn geometry(corner: Corner, orb: [f32; 4], card: Option<[f32; 4]>) -> LevelGeometry {
    let grows_left = matches!(corner, Corner::TopRight | Corner::BottomRight);
    let (cx, cy) = (orb[0] + orb[2] * 0.5, orb[1] + orb[3] * 0.5);
    let (x0, x1, pad_left, pad_right, anchor) = match card {
        None if grows_left => (cx - STRIP_W, cx, 16.0, 36.0, cx),
        None => (cx, cx + STRIP_W, 36.0, 16.0, cx),
        Some(card) if grows_left => {
            let (x0, x1) = (card[0] + 12.0, orb[0] + 6.0);
            (x0, x1, 14.0, 24.0, x1)
        }
        Some(card) => {
            let (x0, x1) = (orb[0] + orb[2] - 6.0, card[0] + card[2] - 12.0);
            (x0, x1, 24.0, 14.0, x0)
        }
    };
    LevelGeometry {
        strip: [x0, cy - STRIP_H * 0.5, x1 - x0, STRIP_H],
        anchor,
        grows_left,
        content: [x0 + pad_left, x1 - pad_right],
        cy,
        in_card: card.is_some(),
    }
}

impl LevelGeometry {
    pub fn strip_at(&self, t: f32) -> [f32; 4] {
        let w = self.strip[2] * t.clamp(0.0, 1.0);
        let x = if self.grows_left { self.anchor - w } else { self.anchor };
        [x, self.strip[1], w, self.strip[3]]
    }

    /// How far the strip must be drawn out before all of `x0..x1` is under it.
    fn reach(&self, x0: f32, x1: f32) -> f32 {
        let far = if self.grows_left { x0 } else { x1 };
        (self.anchor - far).abs() / self.strip[2].max(1.0)
    }
}

/// The level dial and the strip's plain flag, for the orb shader.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct LevelLook {
    pub dial: f32,
    pub muted: f32,
    pub plain_strip: f32,
}

pub struct LevelRuntime {
    timer: LevelTimer,
    /// The kind last shown, kept while the strip slides back.
    last: Option<LevelKind>,
    /// The debug command's values, in place of the live ones.
    pinned: Option<(f32, bool)>,
    /// The last idle countdown, kept while the strip slides back.
    idle_shown: Option<crate::idle::IdleCountdown>,
    strip: Tween,
    strip_alpha: Tween,
    dial: Eased,
    level: Eased,
    muted: Eased,
    geometry: Option<LevelGeometry>,
}

impl Default for LevelRuntime {
    fn default() -> Self {
        Self {
            timer: LevelTimer::default(),
            last: None,
            pinned: None,
            idle_shown: None,
            strip: Tween::new(0.0, STRIP_MS, STRIP_CURVE),
            strip_alpha: Tween::new(0.0, STRIP_FADE_MS, EASE),
            dial: Eased::default(),
            level: Eased::default(),
            muted: Eased::default(),
            geometry: None,
        }
    }
}

impl Shell {
    /// A Level change: shows or updates the strip and the dial for `kind`.
    pub fn show_level(&mut self, kind: LevelKind, pinned: Option<(f32, bool)>) {
        if self.locked || !self.params.enabled || self.stands_aside {
            return;
        }
        let change = self.level.timer.show(kind);
        self.level.pinned = pinned;
        self.level.last = Some(kind);
        self.fold_arrival_now();
        if change == Show::First && self.level.dial.value < 0.01
            && let Some(level) = self.level_content(kind).dial
        {
            self.level.level.snap(level);
        }
        if change != Show::Update {
            // A drawn-out crown strip narrows into this one rather than vanishing.
            let taken = self.crown_yield_strip();
            if taken > 0.0 && self.level.strip.value() < 0.01 {
                let w = self.level.geometry.map_or(STRIP_W, |g| g.strip[2]).max(1.0);
                self.level.strip = Tween::new((taken / w).min(1.0), STRIP_MS, STRIP_CURVE);
                self.level.strip_alpha = Tween::new(1.0, STRIP_FADE_MS, EASE);
            }
        }
    }

    pub fn level_showing(&self) -> bool {
        self.level.timer.kind().is_some()
    }

    /// Level has the orb's face or its strip, or is still handing them back.
    pub fn level_out(&self) -> bool {
        self.level_strip_out() || self.level.dial.value > 0.01
    }

    /// The strip owns the orb's strip slot (the crown's tab and strip stay back).
    pub fn level_strip_out(&self) -> bool {
        self.level_showing() || self.level.strip.value() > 0.01
    }

    /// The drawn-out strip is under `point`.
    pub fn level_contains(&self, point: crate::geom::Point) -> bool {
        let t = self.level.strip.value();
        t > 0.05 && self.level.geometry.is_some_and(|g| spatil_hud::widgets::inside(g.strip_at(t), point))
    }

    /// How much of the card's foot the drawn-out strip covers, 0..1.
    pub fn level_covers_foot(&self) -> f32 {
        match self.level.geometry {
            Some(g) if g.in_card => self.level.strip_alpha.value().clamp(0.0, 1.0),
            _ => 0.0,
        }
    }

    fn level_content(&self, kind: LevelKind) -> LevelContent {
        let (demo, levels, sampled) = (&self.demo.level, &self.system.levels, self.sampled);
        let pick = |sample: &String, live: &String| if sampled { sample.clone() } else { live.clone() };
        match kind {
            LevelKind::Volume => {
                let live = if sampled { (self.control.volume, self.control.muted) } else { (levels.volume, levels.muted) };
                let (level, muted) = self.level.pinned.unwrap_or(live);
                volume_content(level, muted, &pick(&demo.speakers, &levels.speakers))
            }
            LevelKind::Brightness => {
                let live = if sampled { self.control.brightness.unwrap_or(0.0) } else { levels.brightness };
                let level = self.level.pinned.map_or(live, |p| p.0);
                brightness_content(level, &pick(&demo.display, &levels.display))
            }
            LevelKind::Mic => {
                let muted = self.level.pinned.map_or(if sampled { self.control.mic_muted } else { levels.mic_muted }, |p| p.1);
                mic_content(muted, &pick(&self.demo.input, &levels.mic))
            }
            LevelKind::Layout => {
                layout_content(&pick(&demo.layout_name, &levels.layout.0), &pick(&demo.layout_code, &levels.layout.1))
            }
            LevelKind::Idle => {
                let shown = self.level.idle_shown.unwrap_or(crate::idle::IdleCountdown {
                    next: crate::idle::IdleNext::Lock,
                    ends_ms: self.now_ms,
                    length_ms: 1.0,
                });
                crate::idle::countdown_content(&shown, self.now_ms)
            }
        }
    }

    /// The dim's countdown holds the strip out for as long as it runs.
    fn tick_idle_countdown(&mut self) {
        match self.idle_countdown {
            Some(countdown) => {
                self.level.idle_shown = Some(countdown);
                if self.level.timer.kind() == Some(LevelKind::Idle) {
                    self.level.timer.show(LevelKind::Idle);
                } else {
                    self.show_level(LevelKind::Idle, None);
                }
            }
            None if self.level.timer.kind() == Some(LevelKind::Idle) => self.level.timer.hide(),
            None => {}
        }
    }

    pub(crate) fn tick_level(&mut self, dt_ms: f32) -> Next {
        self.tick_idle_countdown();
        if self.locked {
            self.level.timer.hide();
            self.level.strip = Tween::new(0.0, STRIP_MS, STRIP_CURVE);
            self.level.strip_alpha = Tween::new(0.0, STRIP_FADE_MS, EASE);
            self.level.dial.snap(0.0);
            return Next::Rest;
        }
        let passed = self.held_for(self.level.timer.runs, dt_ms);
        self.level.timer.tick(passed);
        let (stiffness, damping) = (self.theme.stiffness, self.theme.damping);
        let dt = dt_ms / 1000.0;
        let showing = self.level.timer.kind();
        let content = self.level.last.map(|k| self.level_content(k));
        let card_settled = self.orb.open_value() < 0.02 || self.orb.open_value() > 0.98;
        let out = showing.is_some() && !self.voice_banner_out() && card_settled;
        let dial_on = showing.is_some()
            && self.agent.phase() == AgentPhase::Idle
            && content.as_ref().is_some_and(|c| c.dial.is_some());

        let level = &mut self.level;
        level.strip.set(out as u8 as f32);
        let mut moves = level.strip.tick(dt_ms);
        level.strip_alpha.set(out as u8 as f32);
        moves |= level.strip_alpha.tick(dt_ms);
        moves |= level.dial.tick(dial_on as u8 as f32, stiffness, damping, dt);
        if let Some(c) = &content {
            if let Some(v) = c.dial {
                moves |= level.level.tick(v, stiffness, damping, dt);
            }
            moves |= level.muted.tick(c.muted as u8 as f32, stiffness, damping, dt);
        }
        if showing.is_none() && level.strip.value() < 0.01 && level.dial.value < 0.01 {
            level.pinned = None;
        }
        let hides = showing.map(|_| self.now_ms + f64::from(self.level.timer.left_ms));
        // The countdown is in whole seconds, rounded up.
        let counts = self.idle_countdown.map(|c| self.now_ms + c.left_ms(self.now_ms) % 1000.0 + 1.0).filter(|_| showing == Some(LevelKind::Idle));
        Next::moving(moves).or(Next::at(counts.or(hides)))
    }

    /// The dial for the orb shader, with the lit opacities written into `marks` while the
    /// level dial outweighs the agent's voice marks.
    pub fn level_look(&self, agent: &mut crate::agent::AgentLook) -> LevelLook {
        let dial = self.level.dial.value.clamp(0.0, 1.0);
        if dial > 0.001 && dial >= agent.voice {
            agent.marks = level_marks(self.level.level.value.clamp(0.0, 1.0));
        }
        LevelLook {
            dial,
            muted: self.level.muted.value.clamp(0.0, 1.0),
            plain_strip: 0.0,
        }
    }

    /// Lays out the strip in the orb's strip slot and draws its content.
    pub fn draw_level(&mut self, hud: &mut HudRenderer) {
        let Some(orb) = self.orb_rect() else {
            self.level.geometry = None;
            return;
        };
        let orb = orb.to_f32();
        let card = self.card_rect().filter(|_| self.orb.open_value() > 0.98);
        let geometry = geometry(self.orb_corner(), orb, card);
        self.level.geometry = Some(geometry);

        let t = self.level.strip.value();
        let alpha = self.level.strip_alpha.value().clamp(0.0, 1.0);
        let Some(content) = self.level.last.filter(|_| alpha > 0.001 && t > 0.001).map(|k| self.level_content(k)) else {
            return;
        };
        let strip = geometry.strip_at(t);
        let (fill, raised) = if geometry.in_card { (Tone::Strip, 0.0) } else { (Tone::Card, 1.0) };
        if let Some(frame) = self.frame.as_mut() {
            frame.crown.strip = strip;
            frame.crown.strip_style = [alpha, raised, 0.0, STRIP_H * 0.5];
            frame.crown.strip_color = fill.rgba();
            frame.level.plain_strip = 1.0;
        }
        if self.hud_log.enabled() {
            self.hud_log.shape("level.strip", "plate", strip, Some(fill.rgba()), STRIP_H * 0.5);
        }

        let mut c = Canvas::new(&self.theme.font, self.hud_log.enabled());
        let shown = |x0: f32, x1: f32| alpha * ((t - geometry.reach(x0, x1)) / 0.06).clamp(0.0, 1.0);
        let [left, right] = geometry.content;
        let cy = geometry.cy;

        c.alpha = shown(left, left + ICON);
        c.icon("level.icon", content.icon, left, cy - ICON * 0.5);

        let value = content.value.text();
        let text_right = match &content.value {
            LevelValue::Percent(_) | LevelValue::Code(_) | LevelValue::Countdown(_) => {
                let weight = match content.value {
                    LevelValue::Countdown(_) => 500 | spatil_hud::text::TABULAR,
                    _ => 500,
                };
                let (h, _) = spatil_hud::text::css_box(&c.font, text::NORMAL, 500);
                let w = c.measure(&value, text::NORMAL, weight, 0.0);
                c.alpha = shown(right - VALUE_BOX, right);
                c.text("level.value", &value, right - w, cy - h * 0.5, text::NORMAL, weight, 0.0, Tone::Text.rgba());
                right - VALUE_BOX - GAP
            }
            LevelValue::Muted => {
                let (h, _) = spatil_hud::text::css_box(&c.font, text::SMALL, 400);
                let w = c.measure(&value, text::SMALL, 400, 0.0);
                c.alpha = shown(right - w, right);
                c.text("level.value", &value, right - w, cy - h * 0.5, text::SMALL, 400, 0.0, Tone::Quiet.rgba());
                right - w - GAP
            }
            LevelValue::None => right,
        };

        let text_x = left + ICON + GAP;
        let width = (text_right - text_x).max(0.0);
        let (title_h, _) = spatil_hud::text::css_box(&c.font, text::ROW, 500);
        let (device_h, _) = spatil_hud::text::css_box(&c.font, text::LABEL, 400);
        let top = cy - (title_h + device_h) * 0.5;
        let (title, _) = spatil_hud::text::fit(&content.title, &c.font, text::ROW, 500, width);
        let (device, _) = spatil_hud::text::fit(&content.device, &c.font, text::LABEL, 400, width);
        c.alpha = shown(text_x, text_right);
        c.text("level.title", &title, text_x, top, text::ROW, 500, 0.0, Tone::Text.rgba());
        c.text("level.device", &device, text_x, top + title_h, text::LABEL, 400, 0.0, Tone::Quiet.rgba());
        self.commit_canvas(hud, c);
    }

    /// IPC `level`: `text` is the kind, `args` are the value (0..1) and muted (> 0.5).
    pub fn level_command(&mut self, kind: &str, args: &[f32]) -> bool {
        let Some(kind) = LevelKind::parse(kind) else {
            return false;
        };
        let value = args.first().copied().unwrap_or(0.0).clamp(0.0, 1.0);
        let muted = args.get(1).is_some_and(|m| *m > 0.5);
        self.show_level(kind, Some((value, muted)));
        true
    }

    pub fn level_report(&self) -> serde_json::Value {
        let content = self.level.last.map(|k| self.level_content(k));
        serde_json::json!({
            "showing": self.level.timer.kind().map(LevelKind::as_str),
            "last": self.level.last.map(LevelKind::as_str),
            "strip": self.level.strip.value(),
            "strip_rect": self.level.geometry.map(|g| g.strip_at(self.level.strip.value())),
            "dial": self.level.dial.value,
            "level": self.level.level.value,
            "title": content.as_ref().map(|c| c.title.clone()),
            "device": content.as_ref().map(|c| c.device.clone()),
            "value": content.as_ref().map(|c| c.value.text()),
            "icon": content.as_ref().map(|c| c.icon),
        })
    }
}

#[cfg(test)]
#[path = "tests/level.rs"]
mod tests;
