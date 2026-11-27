//! The control centre's HUD widgets: switch, slider, text input, buttons, level ring, list row.

use smithay::utils::{Logical, Point};

use crate::config::parse_hex_color;
use crate::renderer::panel::PanelInstance;
use crate::shell::canvas::Canvas;

pub type Rect = [f32; 4];

pub fn hex(h: &str) -> [f32; 4] {
    parse_hex_color(h)
}

fn to_srgb(c: f32) -> f32 {
    if c <= 0.003_130_8 { c * 12.92 } else { 1.055 * c.powf(1.0 / 2.4) - 0.055 }
}

fn to_linear(c: f32) -> f32 {
    if c <= 0.040_45 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
}

/// Mixes two linear colours the way a browser does, in sRGB.
pub fn mix(a: [f32; 4], b: [f32; 4], t: f32) -> [f32; 4] {
    let t = t.clamp(0.0, 1.0);
    let m = |x: f32, y: f32| to_linear(to_srgb(x) + (to_srgb(y) - to_srgb(x)) * t);
    [m(a[0], b[0]), m(a[1], b[1]), m(a[2], b[2]), 1.0]
}

/// A design `rgba(top, alpha)` composited over its real backdrop in sRGB, as an opaque colour.
pub fn over(top: &str, alpha: f32, backdrop: &str) -> [f32; 4] {
    mix(hex(backdrop), hex(top), alpha)
}

/// PROMPT-stage2 "Defined here": hover colours (pressed is the base colour).
pub fn hovered(base: &str) -> &'static str {
    match base.to_ascii_uppercase().as_str() {
        "TRANSPARENT" => "#1D2128",
        "#1D2128" => "#23272E",
        "#2B3037" => "#333841",
        "#262B33" => "#2E333B",
        "#4A90E2" => "#5B9BE6",
        "#9AA3AF" => "#F2F4F8",
        _ => "#23272E",
    }
}

pub fn fill(base: &str, hover: bool) -> [f32; 4] {
    hex(if hover { hovered(base) } else { base })
}

pub fn inside(rect: Rect, point: Point<f64, Logical>) -> bool {
    let (x, y) = (point.x as f32, point.y as f32);
    x >= rect[0] && x < rect[0] + rect[2] && y >= rect[1] && y < rect[1] + rect[3]
}

/// Targets in draw order; the last one under the pointer wins, as it is drawn on top.
#[derive(Debug, Clone)]
pub struct HitList<T> {
    items: Vec<(T, Rect)>,
}

impl<T> Default for HitList<T> {
    fn default() -> Self {
        Self { items: Vec::new() }
    }
}

impl<T: Clone> HitList<T> {
    pub fn clear(&mut self) {
        self.items.clear();
    }

    pub fn push(&mut self, target: T, rect: Rect) {
        self.items.push((target, rect));
    }

    pub fn at(&self, point: Point<f64, Logical>) -> Option<T> {
        self.items.iter().rev().find(|(_, r)| inside(*r, point)).map(|(t, _)| t.clone())
    }

    pub fn rect_of(&self, pred: impl Fn(&T) -> bool) -> Option<Rect> {
        self.items.iter().find(|(t, _)| pred(t)).map(|(_, r)| *r)
    }
}

/// Text centred in `rect` the way a flex button centres it.
#[allow(clippy::too_many_arguments)]
pub fn centred_text(c: &mut Canvas, id: &str, text: &str, rect: Rect, size: f32, weight: u16, color: [f32; 4]) {
    let w = c.measure(text, size, weight, 0.0);
    let (h, _) = crate::text::css_box(&c.font, size, weight);
    c.text(id, text, rect[0] + (rect[2] - w) * 0.5, rect[1] + (rect[3] - h) * 0.5, size, weight, 0.0, color);
}

// ---- Switch: 36x20, padding 2, knob 16 ----

pub const SWITCH_W: f32 = 36.0;
pub const SWITCH_H: f32 = 20.0;

/// `on` is the knob's eased position, 0 (off) to 1 (on).
pub fn switch(c: &mut Canvas, id: &str, rect: Rect, on: f32) {
    let track = mix(hex("#343A43"), hex("#4A90E2"), on);
    let knob = mix(hex("#9AA3AF"), hex("#F2F4F8"), on);
    c.plate(&format!("{id}.track"), rect, rect[3] * 0.5, track);
    let x = rect[0] + 2.0 + on.clamp(0.0, 1.0) * (rect[2] - 4.0 - 16.0);
    c.plate(&format!("{id}.knob"), [x, rect[1] + 2.0, 16.0, 16.0], 8.0, knob);
}

// ---- Slider: 6px track, 16px knob ----

pub const SLIDER_STEP: f32 = 0.05;

pub fn slider_value_at(track: Rect, x: f32) -> f32 {
    ((x - track[0]) / track[2].max(1.0)).clamp(0.0, 1.0)
}

pub fn slider_scroll(value: f32, notches: f32) -> f32 {
    (value + SLIDER_STEP * notches).clamp(0.0, 1.0)
}

pub fn slider_knob(track: Rect, value: f32) -> Rect {
    [track[0] + track[2] * value.clamp(0.0, 1.0) - 8.0, track[1] + track[3] * 0.5 - 8.0, 16.0, 16.0]
}

pub fn slider(c: &mut Canvas, id: &str, track: Rect, value: f32) {
    let v = value.clamp(0.0, 1.0);
    c.plate(&format!("{id}.track"), track, 3.0, hex("#2B3037"));
    c.plate(&format!("{id}.fill"), [track[0], track[1], track[2] * v, track[3]], 3.0, hex("#F2F4F8"));
    let knob = slider_knob(track, v);
    // `box-shadow: 0 1px 4px rgba(0,0,0,.5)`
    let mut shadow = [0.0, 0.0, 0.0, 0.5];
    shadow[3] *= c.alpha;
    let drop = PanelInstance::drop([knob[0], knob[1] + 1.0, 16.0, 16.0], 8.0, 4.0, shadow);
    c.panel(&format!("{id}.knob.shadow"), "shadow", drop, None);
    c.plate(&format!("{id}.knob"), knob, 8.0, hex("#F2F4F8"));
}

// ---- Text input ----

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputKey {
    Backspace,
    Delete,
    Left,
    Right,
    Home,
    End,
    Enter,
    Escape,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputOutcome {
    Edited,
    Submit,
    Cancel,
    Ignored,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct TextInput {
    pub text: String,
    cursor: usize,
    pub password: bool,
    /// The last attempt failed: the ring is amber until the next edit.
    pub error: bool,
}

impl TextInput {
    pub fn password() -> Self {
        Self { password: true, ..Self::default() }
    }

    fn byte(&self, chars: usize) -> usize {
        self.text.char_indices().nth(chars).map_or(self.text.len(), |(i, _)| i)
    }

    fn len(&self) -> usize {
        self.text.chars().count()
    }

    pub fn cursor(&self) -> usize {
        self.cursor
    }

    pub fn insert(&mut self, s: &str) {
        let s: String = s.chars().filter(|c| !c.is_control()).collect();
        if s.is_empty() {
            return;
        }
        let at = self.byte(self.cursor);
        self.text.insert_str(at, &s);
        self.cursor += s.chars().count();
        self.error = false;
    }

    pub fn key(&mut self, key: InputKey) -> InputOutcome {
        match key {
            InputKey::Backspace if self.cursor > 0 => {
                let (a, b) = (self.byte(self.cursor - 1), self.byte(self.cursor));
                self.text.replace_range(a..b, "");
                self.cursor -= 1;
                self.error = false;
            }
            InputKey::Delete if self.cursor < self.len() => {
                let (a, b) = (self.byte(self.cursor), self.byte(self.cursor + 1));
                self.text.replace_range(a..b, "");
                self.error = false;
            }
            InputKey::Left => self.cursor = self.cursor.saturating_sub(1),
            InputKey::Right => self.cursor = (self.cursor + 1).min(self.len()),
            InputKey::Home => self.cursor = 0,
            InputKey::End => self.cursor = self.len(),
            InputKey::Enter => return InputOutcome::Submit,
            InputKey::Escape => return InputOutcome::Cancel,
            _ => return InputOutcome::Ignored,
        }
        InputOutcome::Edited
    }

    /// What is drawn: bullets for a password, with the 2px tracking the design gives them.
    pub fn shown(&self) -> (String, f32) {
        if self.password { ("\u{2022}".repeat(self.len()), 2.0) } else { (self.text.clone(), 0.0) }
    }
}

/// 38px tall, radius 10, `#0F1216`, 12px padding, 13px text; the caret does not blink.
pub fn text_input(c: &mut Canvas, id: &str, rect: Rect, input: &TextInput, focused: bool) {
    c.plate(id, rect, 10.0, hex("#0F1216"));
    if focused || input.error {
        let ring = hex(if input.error { "#F5A524" } else { "#4A90E2" });
        let mut color = ring;
        color[3] *= c.alpha;
        c.panel(&format!("{id}.ring"), "outline", PanelInstance::outline(rect, 10.0, 1.0, color), Some(ring));
    }
    let (shown, tracking) = input.shown();
    let (h, _) = crate::text::css_box(&c.font, 13.0, 400);
    let (x, top) = (rect[0] + 12.0, rect[1] + (rect[3] - h) * 0.5);
    c.text(&format!("{id}.text"), &shown, x, top, 13.0, 400, tracking, hex("#F2F4F8"));
    if focused {
        let before: String = shown.chars().take(input.cursor).collect();
        let cx = x + c.measure(&before, 13.0, 400, tracking);
        c.plate(&format!("{id}.caret"), [cx, top, 1.0, h], 0.0, hex("#F2F4F8"));
    }
}

// ---- Buttons ----

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Style {
    Secondary,
    Accent,
    /// No plate; `#9AA3AF` text that brightens on hover.
    Text,
    /// A plate in this colour (or none until hovered), around an icon.
    Icon(Option<&'static str>),
}

#[allow(clippy::too_many_arguments)]
pub fn button(c: &mut Canvas, id: &str, rect: Rect, radius: f32, style: Style, label: &str, size: f32, weight: u16, hover: bool) {
    match style {
        Style::Secondary => c.plate(id, rect, radius, fill("#2B3037", hover)),
        Style::Accent => c.plate(id, rect, radius, fill("#4A90E2", hover)),
        Style::Text => c.hit(id, rect),
        Style::Icon(Some(base)) => c.plate(id, rect, radius, fill(base, hover)),
        Style::Icon(None) if hover => c.plate(id, rect, radius, hex("#1D2128")),
        Style::Icon(None) => c.hit(id, rect),
    }
    if label.is_empty() {
        return;
    }
    let color = match style {
        Style::Text => fill("#9AA3AF", hover),
        _ => hex("#F2F4F8"),
    };
    centred_text(c, &format!("{id}.label"), label, rect, size, weight, color);
}

// ---- Level ring: r 17.75, stroke 2.5, track #3F4349, around a 30px chip ----

pub fn ring(c: &mut Canvas, id: &str, rect: Rect, level: f32, arc: [f32; 4]) {
    let mut track = hex("#3F4349");
    track[3] *= c.alpha;
    let mut lit = arc;
    lit[3] *= c.alpha;
    c.panel(id, "ring", PanelInstance::arc(rect, 17.75, 1.0, track), Some(hex("#3F4349")));
    if level > 0.0 {
        c.panel(&format!("{id}.arc"), "ring", PanelInstance::arc(rect, 17.75, level.clamp(0.0, 1.0), lit), Some(arc));
    }
}

/// A 30px chip, 4px inside a 38px ring box.
pub fn chip(c: &mut Canvas, id: &str, ring_box: Rect, color: [f32; 4]) -> Rect {
    let r = [ring_box[0] + 4.0, ring_box[1] + 4.0, 30.0, 30.0];
    c.plate(id, r, 15.0, color);
    r
}

// ---- List row: 42px, radius 12, transparent until hovered ----

pub fn row(c: &mut Canvas, id: &str, rect: Rect, hover: bool) {
    if hover {
        c.plate(id, rect, 12.0, hex("#1D2128"));
    } else {
        c.hit(id, rect);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shell::hudlog::hex as hex_out;

    #[test]
    fn rgba_composites_match_the_prompt() {
        assert_eq!(hex_out(over("#F2F4F8", 0.16, "#1D2128")), "#3F4349");
        assert_eq!(hex_out(over("#FFFFFF", 0.07, "#171B22")), "#272B31");
        assert_eq!(hex_out(over("#FFFFFF", 0.06, "#171B22")), "#25292F");
    }

    #[test]
    fn hover_colours_are_the_defined_ones() {
        assert_eq!(hovered("#2B3037"), "#333841");
        assert_eq!(hovered("#4A90E2"), "#5B9BE6");
        assert_eq!(hovered("transparent"), "#1D2128");
        assert_eq!(hovered("#9AA3AF"), "#F2F4F8");
    }

    #[test]
    fn sliders_jump_drag_and_scroll_in_five_percent_steps() {
        let track = [50.0, 369.0, 233.78, 6.0];
        assert_eq!(slider_value_at(track, 50.0), 0.0);
        assert!((slider_value_at(track, 50.0 + 0.74 * 233.78) - 0.74).abs() < 1e-5);
        assert_eq!(slider_value_at(track, 9999.0), 1.0, "a drag past the end pins at full");
        assert_eq!(slider_value_at(track, -50.0), 0.0);
        assert!((slider_scroll(0.74, 1.0) - 0.79).abs() < 1e-5);
        assert_eq!(slider_scroll(0.98, 1.0), 1.0);
        assert_eq!(slider_scroll(0.02, -1.0), 0.0);
        let knob = slider_knob(track, 0.74);
        assert!((knob[0] - 214.98).abs() < 0.05 && knob[1] == 364.0, "Main.spec.json #83: {knob:?}");
    }

    #[test]
    fn text_input_edits_like_a_line_editor() {
        let mut input = TextInput::password();
        input.insert("hunter");
        input.insert("22");
        assert_eq!(input.text, "hunter22");
        assert_eq!(input.shown(), ("\u{2022}".repeat(8), 2.0));
        input.key(InputKey::Home);
        input.key(InputKey::Delete);
        assert_eq!(input.text, "unter22");
        input.key(InputKey::End);
        input.key(InputKey::Left);
        input.key(InputKey::Backspace);
        assert_eq!(input.text, "unter2");
        assert_eq!(input.cursor(), 5);
        input.insert("\u{0007}é");
        assert_eq!(input.text, "unteré2", "control characters are dropped, the rest is utf-8");
        assert_eq!(input.key(InputKey::Enter), InputOutcome::Submit);
        assert_eq!(input.key(InputKey::Escape), InputOutcome::Cancel);
        input.error = true;
        input.key(InputKey::Backspace);
        assert!(!input.error, "editing clears the amber ring");
    }

    #[test]
    fn the_topmost_target_wins() {
        let mut hits = HitList::default();
        hits.push("tile", [0.0, 0.0, 100.0, 50.0]);
        hits.push("chip", [10.0, 10.0, 30.0, 30.0]);
        assert_eq!(hits.at((20.0, 20.0).into()), Some("chip"));
        assert_eq!(hits.at((80.0, 20.0).into()), Some("tile"));
        assert_eq!(hits.at((200.0, 20.0).into()), None);
    }
}
