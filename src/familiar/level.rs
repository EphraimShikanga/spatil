//! Level: the orb's on-screen display for volume, brightness, the microphone and the layout.

use crate::config::parse_hex_color;
use crate::renderer::orb::Corner;
use crate::familiar::agent::{AgentPhase, MARKS};
use crate::hud::canvas::Canvas;
use crate::hud::motion::{EASE, Tween};
use crate::hud::motion::Eased;
use crate::state::SpatilState;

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
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum LevelValue {
    Percent(u32),
    Muted,
    Code(String),
    None,
}

impl LevelValue {
    pub fn text(&self) -> String {
        match self {
            Self::Percent(p) => format!("{p}%"),
            Self::Muted => "Muted".to_string(),
            Self::Code(code) => code.clone(),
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

pub fn volume_content(level: f32, muted: bool, device: &str) -> LevelContent {
    LevelContent {
        icon: if muted { "level-muted" } else { "volume" },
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
        icon: if muted { "level-mic-off" } else { "mic" },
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
}

impl LevelTimer {
    pub fn show(&mut self, kind: LevelKind) -> Show {
        let change = match self.kind {
            None => Show::First,
            Some(k) if k == kind => Show::Update,
            Some(_) => Show::Swap,
        };
        self.kind = Some(kind);
        self.left_ms = LEVEL_HOLD_MS;
        change
    }

    pub fn tick(&mut self, dt_ms: f32) {
        if self.kind.is_none() {
            return;
        }
        self.left_ms -= dt_ms;
        if self.left_ms <= 0.0 {
            self.hide();
        }
    }

    pub fn hide(&mut self) {
        self.kind = None;
        self.left_ms = 0.0;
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
    strip: Tween,
    strip_alpha: Tween,
    dial: Eased,
    level: Eased,
    muted: Eased,
    geometry: Option<LevelGeometry>,
    /// The layout's name and code, read when a layout change is shown.
    layout: (String, String),
}

impl Default for LevelRuntime {
    fn default() -> Self {
        Self {
            timer: LevelTimer::default(),
            last: None,
            pinned: None,
            strip: Tween::new(0.0, STRIP_MS, STRIP_CURVE),
            strip_alpha: Tween::new(0.0, STRIP_FADE_MS, EASE),
            dial: Eased::default(),
            level: Eased::default(),
            muted: Eased::default(),
            geometry: None,
            layout: (String::new(), String::new()),
        }
    }
}

impl SpatilState {
    /// A Level change: shows or updates the strip and the dial for `kind`.
    pub fn show_level(&mut self, kind: LevelKind, pinned: Option<(f32, bool)>) {
        if self.session_locked() || !self.wgpu_state.orb.enabled || self.orb_stands_aside() {
            return;
        }
        if kind == LevelKind::Layout && self.fixture.is_none() {
            self.level.layout = self.current_layout();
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

    /// The strip owns the orb's strip slot (the crown's tab and strip stay back).
    pub fn level_strip_out(&self) -> bool {
        self.level_showing() || self.level.strip.value() > 0.01
    }

    /// The drawn-out strip is under `point`.
    pub fn level_contains(&self, point: smithay::utils::Point<f64, smithay::utils::Logical>) -> bool {
        let t = self.level.strip.value();
        t > 0.05 && self.level.geometry.is_some_and(|g| crate::hud::widgets::inside(g.strip_at(t), point))
    }

    /// How much of the card's foot the drawn-out strip covers, 0..1.
    pub fn level_covers_foot(&self) -> f32 {
        match self.level.geometry {
            Some(g) if g.in_card => self.level.strip_alpha.value().clamp(0.0, 1.0),
            _ => 0.0,
        }
    }

    fn level_content(&self, kind: LevelKind) -> LevelContent {
        let demo = &self.demo.level;
        let fixture = self.fixture.as_ref();
        match kind {
            LevelKind::Volume => {
                let master = self.sound.as_ref().and_then(|s| s.master());
                let live = match (fixture, master) {
                    (Some(f), _) => (f.volume, false),
                    (None, Some(m)) => (m.volume, m.muted),
                    (None, None) => self.audio_status.as_ref().map_or((0.0, false), |a| (a.volume, false)),
                };
                let (level, muted) = self.level.pinned.unwrap_or(live);
                let device = match (fixture, master) {
                    (Some(_), _) => demo.speakers.clone(),
                    (None, Some(m)) => crate::services::sanitize::sanitize(&m.name),
                    (None, None) => "Output".to_string(),
                };
                volume_content(level, muted, &device)
            }
            LevelKind::Brightness => {
                let live = match fixture {
                    Some(f) => f.brightness.unwrap_or(0.0),
                    None => self.backlight.as_ref().map_or(0.0, |b| b.level()),
                };
                let level = self.level.pinned.map_or(live, |p| p.0);
                let device = match (fixture, self.backlight.as_ref()) {
                    (Some(_), _) => demo.display.clone(),
                    (None, Some(b)) if !b.internal => "Display".to_string(),
                    _ => "Built-in display".to_string(),
                };
                brightness_content(level, &device)
            }
            LevelKind::Mic => {
                let input = self.sound.as_ref().and_then(|s| s.input());
                let live = input.is_some_and(|s| s.muted);
                let muted = self.level.pinned.map_or(live, |p| p.1);
                let device = match (fixture, input) {
                    (Some(_), _) => self.demo.input.clone(),
                    (None, Some(s)) => crate::services::sanitize::sanitize(&s.name),
                    (None, None) => "Microphone".to_string(),
                };
                mic_content(muted, &device)
            }
            LevelKind::Layout => {
                let (name, code) = match fixture {
                    Some(_) => (demo.layout_name.clone(), demo.layout_code.clone()),
                    None => self.level.layout.clone(),
                };
                layout_content(&name, &code)
            }
        }
    }

    /// The active xkb layout's name and its short code.
    pub fn current_layout(&mut self) -> (String, String) {
        let Some(keyboard) = self.seat.get_keyboard() else {
            return (String::new(), String::new());
        };
        let (name, index) = keyboard.with_xkb_state(self, |ctx| {
            let xkb = ctx.xkb().lock().unwrap();
            let layout = xkb.active_layout();
            (xkb.layout_name(layout).to_string(), layout.0 as usize)
        });
        let code = layout_code(&self.config.keyboard.xkb_layout, index, &name);
        (name, code)
    }

    pub fn tick_level(&mut self, dt_ms: f32) {
        if self.session_locked() {
            self.level.timer.hide();
            self.level.strip = Tween::new(0.0, STRIP_MS, STRIP_CURVE);
            self.level.strip_alpha = Tween::new(0.0, STRIP_FADE_MS, EASE);
            self.level.dial.snap(0.0);
            return;
        }
        self.level.timer.tick(dt_ms);
        let (stiffness, damping) = (self.config.animation.spring_stiffness, self.config.animation.spring_damping);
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
        level.strip.tick(dt_ms);
        level.strip_alpha.set(out as u8 as f32);
        level.strip_alpha.tick(dt_ms);
        level.dial.tick(dial_on as u8 as f32, stiffness, damping, dt);
        if let Some(c) = &content {
            if let Some(v) = c.dial {
                level.level.tick(v, stiffness, damping, dt);
            }
            level.muted.tick(c.muted as u8 as f32, stiffness, damping, dt);
        }
        if showing.is_none() && level.strip.value() < 0.01 && level.dial.value < 0.01 {
            level.pinned = None;
        }
    }

    /// The dial for the orb shader, with the lit opacities written into `marks` while the
    /// level dial outweighs the agent's voice marks.
    pub fn level_look(&self, agent: &mut crate::familiar::agent::AgentLook) -> LevelLook {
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
    pub fn draw_level(&mut self) {
        let Some(orb) = self.orb_rect() else {
            self.level.geometry = None;
            return;
        };
        let orb = [orb.loc.x as f32, orb.loc.y as f32, orb.size.w as f32, orb.size.h as f32];
        let card = self.card_rect().filter(|_| self.orb.open_value() > 0.98);
        let geometry = geometry(self.orb_corner(), orb, card);
        self.level.geometry = Some(geometry);

        let t = self.level.strip.value();
        let alpha = self.level.strip_alpha.value().clamp(0.0, 1.0);
        let Some(content) = self.level.last.filter(|_| alpha > 0.001 && t > 0.001).map(|k| self.level_content(k)) else {
            return;
        };
        let strip = geometry.strip_at(t);
        let (fill, raised) = if geometry.in_card { ("#22272F", 0.0) } else { ("#171B22", 1.0) };
        if let Some(frame) = self.wgpu_state.orb_frame.as_mut() {
            frame.crown.strip = strip;
            frame.crown.strip_style = [alpha, raised, 0.0, STRIP_H * 0.5];
            frame.crown.strip_color = parse_hex_color(fill);
            frame.level.plain_strip = 1.0;
        }
        if self.hud_log.enabled() {
            self.hud_log.shape("level.strip", "plate", strip, Some(parse_hex_color(fill)), STRIP_H * 0.5);
        }

        let hex = crate::hud::widgets::hex;
        let mut c = Canvas::new(&self.config.shell.font, self.hud_log.enabled());
        let shown = |x0: f32, x1: f32| alpha * ((t - geometry.reach(x0, x1)) / 0.06).clamp(0.0, 1.0);
        let [left, right] = geometry.content;
        let cy = geometry.cy;

        c.alpha = shown(left, left + ICON);
        c.icon("level.icon", content.icon, left, cy - ICON * 0.5);

        let value = content.value.text();
        let text_right = match &content.value {
            LevelValue::Percent(_) | LevelValue::Code(_) => {
                let (h, _) = crate::hud::text::css_box(&c.font, 13.0, 500);
                let w = c.measure(&value, 13.0, 500, 0.0);
                c.alpha = shown(right - VALUE_BOX, right);
                c.text("level.value", &value, right - w, cy - h * 0.5, 13.0, 500, 0.0, hex("#F2F4F8"));
                right - VALUE_BOX - GAP
            }
            LevelValue::Muted => {
                let (h, _) = crate::hud::text::css_box(&c.font, 12.0, 400);
                let w = c.measure(&value, 12.0, 400, 0.0);
                c.alpha = shown(right - w, right);
                c.text("level.value", &value, right - w, cy - h * 0.5, 12.0, 400, 0.0, hex("#9AA3AF"));
                right - w - GAP
            }
            LevelValue::None => right,
        };

        let text_x = left + ICON + GAP;
        let width = (text_right - text_x).max(0.0);
        let (title_h, _) = crate::hud::text::css_box(&c.font, 12.5, 500);
        let (device_h, _) = crate::hud::text::css_box(&c.font, 11.0, 400);
        let top = cy - (title_h + device_h) * 0.5;
        let (title, _) = crate::hud::text::fit(&content.title, &c.font, 12.5, 500, width);
        let (device, _) = crate::hud::text::fit(&content.device, &c.font, 11.0, 400, width);
        c.alpha = shown(text_x, text_right);
        c.text("level.title", &title, text_x, top, 12.5, 500, 0.0, hex("#F2F4F8"));
        c.text("level.device", &device, text_x, top + title_h, 11.0, 400, 0.0, hex("#9AA3AF"));
        self.commit_canvas(c);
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
mod tests {
    use super::*;

    #[test]
    fn the_marks_fill_clockwise_from_one_and_twelve_is_full() {
        let m = level_marks(0.62);
        // The design's 0.62: 0.62 × 12 = 7.44, so one to seven are lit and eight is 44% lit.
        for i in 1..=7 {
            assert_eq!(m[i], 1.0, "mark {i}");
        }
        assert!((m[8] - 0.44).abs() < 1e-4, "{}", m[8]);
        assert_eq!(m[9], 0.0);
        assert_eq!(m[0], 0.0, "twelve o'clock is the last");
        let b = level_marks(0.40);
        assert_eq!(&b[1..5], &[1.0; 4]);
        assert!((b[5] - 0.8).abs() < 1e-4);
        assert_eq!(level_marks(1.0), [1.0; MARKS]);
        assert_eq!(level_marks(0.0), [0.0; MARKS]);
    }

    const ORB: [f32; 4] = [360.0, 116.0, 56.0, 56.0];

    #[test]
    fn the_closed_strip_is_the_spec_rect() {
        let g = geometry(Corner::BottomRight, ORB, None);
        assert_eq!(g.strip, [160.0, 122.0, 228.0, 44.0], "the design's strip");
        assert_eq!(g.content, [176.0, 352.0], "its content box");
        assert_eq!(g.strip_at(0.5)[0] + g.strip_at(0.5)[2], g.anchor, "it grows away from the orb");
    }

    #[test]
    fn a_left_orb_grows_its_strip_right_with_the_insets_swapped() {
        let g = geometry(Corner::BottomLeft, [24.0, 116.0, 56.0, 56.0], None);
        assert_eq!(g.strip, [52.0, 122.0, 228.0, 44.0]);
        assert_eq!(g.content, [52.0 + 36.0, 280.0 - 16.0]);
        assert!(!g.grows_left);
    }

    #[test]
    fn with_the_card_open_the_strip_covers_the_foot() {
        let card = [48.0, 1250.0, 380.0, 200.0];
        let g = geometry(Corner::BottomRight, [360.0, 1382.0, 56.0, 56.0], Some(card));
        assert_eq!(g.strip, [60.0, 1388.0, 306.0, 44.0], "the design's strip over the foot");
        assert_eq!(g.content, [74.0, 342.0], "its content box");
    }

    #[test]
    fn the_value_text_follows_the_kind() {
        assert_eq!(volume_content(0.62, false, "x").value.text(), "62%");
        assert_eq!(volume_content(0.62, true, "x").value.text(), "Muted");
        assert_eq!(volume_content(0.62, true, "x").icon, "level-muted");
        assert_eq!(brightness_content(0.4, "x").value.text(), "40%");
        assert_eq!(mic_content(true, "x").title, "Microphone off");
        assert_eq!(mic_content(false, "x").icon, "mic");
        assert_eq!(mic_content(true, "x").dial, None);
        assert_eq!(layout_content("French (AZERTY)", "FR").value.text(), "FR");
        assert_eq!(percent(0.625), 63);
    }

    #[test]
    fn layout_codes_are_short_and_uppercase() {
        assert_eq!(layout_code("us,fr", 1, "French"), "FR");
        assert_eq!(layout_code("us", 0, "English (US)"), "US");
        assert_eq!(layout_code(" de , latam", 1, "Spanish (Latin American)"), "LAT");
        assert_eq!(layout_code("us,fr", 0, "English (Dvorak)"), "US");
        assert_eq!(layout_code("", 0, "English (US)"), "ENG");
        assert_eq!(layout_code("us", 3, "Arabic"), "ARA");
        assert_eq!(layout_code("", 0, ""), "");
    }

    #[test]
    fn the_timer_shows_updates_swaps_and_hides() {
        let mut t = LevelTimer::default();
        assert_eq!(t.show(LevelKind::Volume), Show::First);
        t.tick(1000.0);
        assert_eq!(t.show(LevelKind::Volume), Show::Update, "a repeat updates in place");
        t.tick(1400.0);
        assert_eq!(t.kind(), Some(LevelKind::Volume), "the repeat restarted the hold");
        assert_eq!(t.show(LevelKind::Brightness), Show::Swap, "another kind swaps in place");
        t.tick(LEVEL_HOLD_MS - 1.0);
        assert_eq!(t.kind(), Some(LevelKind::Brightness));
        t.tick(1.0);
        assert_eq!(t.kind(), None, "hidden 1.5s after the last change");
        assert_eq!(t.show(LevelKind::Mic), Show::First);
    }
}
