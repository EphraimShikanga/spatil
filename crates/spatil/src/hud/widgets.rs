//! The HUD widgets: switch, sliders, text input, buttons, rings, rows, segmented controls,
//! cards, chips, steps, swatches, the month grid, grouped rows, confirm rows and dropdowns.

use std::collections::HashMap;

use spatil_config::parse_hex_color;

use crate::hud::render::panel::PanelInstance;
use crate::hud::canvas::Canvas;
use crate::hud::motion::Eased;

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

/// Hover colours (pressed is the base colour).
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

pub fn with_alpha(mut color: [f32; 4], alpha: f32) -> [f32; 4] {
    color[3] *= alpha;
    color
}

/// `color` at the canvas's current opacity, for panels built by hand.
pub fn with_canvas_alpha(c: &Canvas, mut color: [f32; 4]) -> [f32; 4] {
    color[3] *= c.alpha;
    color
}

pub fn fill(base: &str, hover: bool) -> [f32; 4] {
    hex(if hover { hovered(base) } else { base })
}

pub fn inside(rect: Rect, point: impl Into<(f64, f64)>) -> bool {
    let (x, y) = point.into();
    let (x, y) = (x as f32, y as f32);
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

    pub fn at(&self, point: impl Into<(f64, f64)>) -> Option<T> {
        let point = point.into();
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
    let (h, _) = crate::hud::text::css_box(&c.font, size, weight);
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

// ---- Disabled: text-3, no hover, no click ----

pub const TEXT_3: &str = "#5F6672";

/// The icon colours a Disabled row's glyph is recoloured from.
pub const DISABLED_ICON: [(&str, &str); 4] =
    [("currentColor", TEXT_3), ("#F2F4F8", TEXT_3), ("#C9CFD8", TEXT_3), ("#9AA3AF", TEXT_3)];

pub fn disabled_icon(c: &mut Canvas, id: &str, name: &str, x: f32, y: f32) {
    c.icon_with(id, name, x, y, &DISABLED_ICON);
}

/// A switch that answers nothing: drawn off at 50% opacity. Push no hit for it.
pub fn switch_disabled(c: &mut Canvas, id: &str, rect: Rect) {
    let saved = c.alpha;
    c.alpha *= 0.5;
    switch(c, id, rect, 0.0);
    c.alpha = saved;
}

// ---- Empty line: one 12.5/400 line in a 42px row, at the list's text edge ----

pub const EMPTY_ROW: f32 = 42.0;

/// "No networks found" and the like, in place of a list whose text starts at `x`.
pub fn empty_line(c: &mut Canvas, id: &str, x: f32, top: f32, text: &str) {
    let (h, _) = crate::hud::text::css_box(&c.font, 12.5, 400);
    c.text(id, text, x, top + (EMPTY_ROW - h) * 0.5, 12.5, 400, 0.0, hex("#9AA3AF"));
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
    let (h, _) = crate::hud::text::css_box(&c.font, 13.0, 400);
    let (x, top) = (rect[0] + 12.0, rect[1] + (rect[3] - h) * 0.5);
    c.text(&format!("{id}.text"), &shown, x, top, 13.0, 400, tracking, hex("#F2F4F8"));
    if focused {
        let before: String = shown.chars().take(input.cursor()).collect();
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
    centred_text(c, id, label, rect, size, weight, color);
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

// ---- Section label: 11/500 uppercase, +0.6 tracking, an optional rule and trailing note ----

/// `label` at (`x`, `top`); a 1px rule from 10px after it to `right` (or to 10px before
/// `trailing`, drawn 11/400 right-aligned at `right`). Returns the label's width.
#[allow(clippy::too_many_arguments)]
pub fn section_label(c: &mut Canvas, id: &str, x: f32, top: f32, right: f32, label: &str, rule: bool, trailing: Option<&str>) -> f32 {
    let w = c.text(&format!("{id}.label"), &label.to_uppercase(), x, top, 11.0, 500, 0.6, hex("#9AA3AF"));
    let mut end = right;
    if let Some(note) = trailing {
        let nw = c.measure(note, 11.0, 400, 0.0);
        end = right - nw - 10.0;
        c.text(&format!("{id}.status"), note, right - nw, top, 11.0, 400, 0.0, hex("#9AA3AF"));
    }
    if rule {
        let x0 = x + w + 10.0;
        // rgba(255,255,255,.07) over #171B22
        c.plate(&format!("{id}.rule"), [x0, top + 7.0, end - x0, 1.0], 0.0, over("#FFFFFF", 0.07, "#171B22"));
    }
    w
}

// ---- Segmented control ----

/// Segment rects inside `track` (padding `pad`, `gap` apart): equal columns, or each as
/// wide as `widths` says (content plus padding), packed from the left.
pub fn segment_rects(track: Rect, n: usize, pad: f32, gap: f32, height: f32, widths: Option<&[f32]>) -> Vec<Rect> {
    let inner_w = track[2] - pad * 2.0;
    let y = track[1] + pad;
    match widths {
        None => {
            let w = (inner_w - gap * (n as f32 - 1.0)) / n as f32;
            (0..n).map(|i| [track[0] + pad + (w + gap) * i as f32, y, w, height]).collect()
        }
        Some(ws) => {
            let mut x = track[0] + pad;
            ws.iter()
                .map(|w| {
                    let r = [x, y, *w, height];
                    x += w + gap;
                    r
                })
                .collect()
        }
    }
}

/// The track of a segmented control and its selected segment's plate.
#[allow(clippy::too_many_arguments)]
pub fn segmented(c: &mut Canvas, id: &str, track: Rect, radius: f32, track_color: &str, segments: &[Rect], seg_radius: f32, selected: usize, selected_color: &str) {
    c.plate(&format!("{id}.track"), track, radius, hex(track_color));
    for (i, r) in segments.iter().enumerate() {
        if i == selected {
            c.plate(&format!("{id}.{i}"), *r, seg_radius, hex(selected_color));
        } else {
            c.hit(&format!("{id}.{i}"), *r);
        }
    }
}

// ---- Radio list: rows in a group plate, a check on the chosen one ----

pub fn radio_rows(group: Rect, pad: f32, row_h: f32, n: usize) -> Vec<Rect> {
    (0..n).map(|i| [group[0], group[1] + pad + row_h * i as f32, group[2], row_h]).collect()
}

// ---- Selectable card: a plate with an inset outline when chosen ----

/// `ring`: (width, colour) of the inset outline, if any.
pub fn card(c: &mut Canvas, id: &str, rect: Rect, radius: f32, fill: [f32; 4], ring: Option<(f32, [f32; 4])>) {
    c.plate(id, rect, radius, fill);
    if let Some((w, color)) = ring {
        let mut col = color;
        col[3] *= c.alpha;
        c.panel(&format!("{id}.ring"), "outline", PanelInstance::outline(rect, radius, w, col), Some(color));
    }
}

// ---- Chips: pills 30 tall, 12px padding, radius 15 ----

pub fn chip_width(c: &Canvas, label: &str) -> f32 {
    c.measure(label, 12.0, 500, 0.0) + 24.0
}

/// A selectable pill: `#2E333B`/`#F2F4F8` when selected, `#1D2128`/`#C9CFD8` otherwise.
pub fn pill(c: &mut Canvas, id: &str, rect: Rect, label: &str, selected: bool, hover: bool) {
    let (bg, fg) = if selected { ("#2E333B", "#F2F4F8") } else { ("#1D2128", "#C9CFD8") };
    c.plate(id, rect, rect[3] * 0.5, fill(bg, hover && !selected));
    centred_text(c, id, label, rect, 12.0, 500, hex(fg));
}

/// An outline pill: transparent with a 1px inset ring of white 12% over the card.
pub fn outline_pill(c: &mut Canvas, id: &str, rect: Rect, label: &str, hover: bool) {
    if hover {
        c.plate(&format!("{id}.hover"), rect, rect[3] * 0.5, hex("#1D2128"));
    }
    let ring = over("#FFFFFF", 0.12, "#171B22");
    let mut col = ring;
    col[3] *= c.alpha;
    c.panel(id, "outline", PanelInstance::outline(rect, rect[3] * 0.5, 1.0, col), Some(ring));
    centred_text(c, id, label, rect, 12.0, 500, fill("#9AA3AF", hover));
}

// ---- Step states (AgentRun): done, current, pending ----

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Done,
    Current,
    Pending,
}

pub fn step_of(index: usize, current: usize) -> Step {
    match index.cmp(&current) {
        std::cmp::Ordering::Less => Step::Done,
        std::cmp::Ordering::Equal => Step::Current,
        std::cmp::Ordering::Greater => Step::Pending,
    }
}

/// The 20px marker of a step at `rect`.
pub fn step_mark(c: &mut Canvas, id: &str, rect: Rect, step: Step) {
    match step {
        Step::Done => {
            c.plate(&format!("{id}.mark"), rect, 10.0, hex("#F2F4F8"));
            c.icon(&format!("{id}.check"), "check-dark", rect[0] + 4.0, rect[1] + 4.0);
        }
        Step::Current => {
            let ring = hex("#4A90E2");
            let mut col = ring;
            col[3] *= c.alpha;
            c.panel(&format!("{id}.mark"), "outline", PanelInstance::outline(rect, 10.0, 2.0, col), Some(ring));
            c.plate(&format!("{id}.dot"), [rect[0] + 6.0, rect[1] + 6.0, 8.0, 8.0], 4.0, ring);
        }
        Step::Pending => {
            let ring = hex("#3A404A");
            let mut col = ring;
            col[3] *= c.alpha;
            c.panel(&format!("{id}.mark"), "outline", PanelInstance::outline(rect, 10.0, 1.5, col), Some(ring));
        }
    }
}

// ---- Swatches ----

/// A colour disc; the chosen one has a 2px gap in `gap` and a 2px `#F2F4F8` ring around it.
pub fn swatch(c: &mut Canvas, id: &str, rect: Rect, color: [f32; 4], selected: bool, gap: [f32; 4]) {
    let r = rect[2] * 0.5;
    if selected {
        let mut outer = hex("#F2F4F8");
        outer[3] *= c.alpha;
        let mut inner = gap;
        inner[3] *= c.alpha;
        c.panel(&format!("{id}.ring"), "ring", PanelInstance::ring(rect, r, 4.0, outer), Some(hex("#F2F4F8")));
        c.panel(&format!("{id}.gap"), "ring", PanelInstance::ring(rect, r, 2.0, inner), Some(gap));
    }
    c.plate(id, rect, r, color);
}

/// A colour well: a rounded square with a 1px inset ring of white 15% over its colour.
pub fn colour_well(c: &mut Canvas, id: &str, rect: Rect, radius: f32, color: &str) {
    c.plate(id, rect, radius, hex(color));
    let ring = over("#FFFFFF", 0.15, color);
    let mut col = ring;
    col[3] *= c.alpha;
    c.panel(&format!("{id}.ring"), "outline", PanelInstance::outline(rect, radius, 1.0, col), Some(ring));
}

// ---- Big ring (Battery): 76px, stroke 4, round-capped arc from twelve ----

pub fn big_ring(c: &mut Canvas, id: &str, rect: Rect, level: f32, backdrop: &str) {
    let track = over("#F2F4F8", 0.14, backdrop);
    let r = 34.0 * rect[2] / 76.0;
    let mut t = track;
    t[3] *= c.alpha;
    c.panel(id, "ring", PanelInstance::stroke(rect, r, 4.0, 0.0, 1.0, false, t), Some(track));
    if level > 0.0 {
        let mut lit = hex("#F2F4F8");
        lit[3] *= c.alpha;
        c.panel(&format!("{id}.arc"), "ring", PanelInstance::stroke(rect, r, 4.0, 0.0, level.clamp(0.0, 1.0), true, lit), Some(hex("#F2F4F8")));
    }
}

// ---- Month grid (Calendar): Monday first, as many weeks as the month needs ----

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Day {
    pub year: i32,
    pub month: u32,
    pub day: u32,
    pub in_month: bool,
}

pub fn days_in_month(year: i32, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        _ if (year % 4 == 0 && year % 100 != 0) || year % 400 == 0 => 29,
        _ => 28,
    }
}

/// 0 = Monday … 6 = Sunday (Sakamoto).
pub fn weekday(year: i32, month: u32, day: u32) -> u32 {
    const T: [i32; 12] = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];
    let y = if month < 3 { year - 1 } else { year };
    let sunday_first = (y + y / 4 - y / 100 + y / 400 + T[(month - 1) as usize] + day as i32).rem_euclid(7);
    ((sunday_first + 6) % 7) as u32
}

pub fn add_months(year: i32, month: u32, delta: i32) -> (i32, u32) {
    let m = year * 12 + month as i32 - 1 + delta;
    (m.div_euclid(12), (m.rem_euclid(12) + 1) as u32)
}

/// The weeks shown for a month: from the Monday on or before the 1st to the Sunday on or
/// after the last day.
pub fn month_cells(year: i32, month: u32) -> Vec<Day> {
    let lead = weekday(year, month, 1);
    let days = days_in_month(year, month);
    let (py, pm) = add_months(year, month, -1);
    let (ny, nm) = add_months(year, month, 1);
    let prev_days = days_in_month(py, pm);
    let mut out: Vec<Day> = (0..lead).map(|i| Day { year: py, month: pm, day: prev_days - lead + 1 + i, in_month: false }).collect();
    out.extend((1..=days).map(|d| Day { year, month, day: d, in_month: true }));
    let mut next = 1;
    while out.len() % 7 != 0 {
        out.push(Day { year: ny, month: nm, day: next, in_month: false });
        next += 1;
    }
    out
}

pub const MONTHS: [&str; 12] = [
    "January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December",
];

// ---- Grouped rows: a plate with 1px dividers between rows ----

/// Dividers between rows of `heights` in `group`, inset `left`/`right`, white 6% over `#1D2128`.
pub fn dividers(group: Rect, top_pad: f32, heights: &[f32], left: f32, right: f32) -> Vec<Rect> {
    let mut y = group[1] + top_pad;
    let mut out = Vec::new();
    for (i, h) in heights.iter().enumerate() {
        y += h;
        if i + 1 < heights.len() {
            out.push([group[0] + left, y, group[2] - left - right, 1.0]);
        }
    }
    out
}

// ---- Dropdown (closed): a plate, the value, a chevron ----

/// The closed dropdown's paddings: (left, value to chevron, right).
pub type DropPad = (f32, f32, f32);

/// `chevron` is the icon's name and size; returns the dropdown's rect, right-aligned at `right`.
#[allow(clippy::too_many_arguments)]
pub fn dropdown(c: &mut Canvas, id: &str, right: f32, top: f32, height: f32, radius: f32, color: &str, value: &str, size: f32, pad: DropPad, chevron: (&str, f32), hover: bool) -> Rect {
    let tw = c.measure(value, size, 400, 0.0);
    let w = pad.0 + tw + pad.1 + chevron.1 + pad.2;
    let rect = [right - w, top, w, height];
    c.plate(id, rect, radius, fill(color, hover));
    let (h, _) = crate::hud::text::css_box(&c.font, size, 400);
    c.text(id, value, rect[0] + pad.0, top + (height - h) * 0.5, size, 400, 0.0, hex("#F2F4F8"));
    c.icon(&format!("{id}.chevron"), chevron.0, rect[0] + pad.0 + tw + pad.1, top + (height - chevron.1) * 0.5);
    rect
}

// ---- Small slider (per-app volume): 4px track, 12px knob ----

pub fn small_slider(c: &mut Canvas, id: &str, track: Rect, value: f32) {
    let v = value.clamp(0.0, 1.0);
    c.plate(&format!("{id}.track"), track, 2.0, hex("#2B3037"));
    c.plate(&format!("{id}.fill"), [track[0], track[1], track[2] * v, track[3]], 2.0, hex("#C9CFD8"));
    let knob = [track[0] + track[2] * v - 6.0, track[1] + track[3] * 0.5 - 6.0, 12.0, 12.0];
    c.plate(&format!("{id}.knob"), knob, 6.0, hex("#F2F4F8"));
}

/// Eased switch knobs by key, so each panel's switches slide.
#[derive(Default)]
pub struct Switches {
    values: HashMap<String, Eased>,
    targets: HashMap<String, f32>,
}

impl Switches {
    /// The knob position for `key`, now heading to `on`; a new key starts where it should be.
    pub fn value(&mut self, key: &str, on: bool) -> f32 {
        let target = on as u8 as f32;
        self.targets.insert(key.to_string(), target);
        self.values
            .entry(key.to_string())
            .or_insert_with(|| {
                let mut e = Eased::default();
                e.snap(target);
                e
            })
            .value
            .clamp(0.0, 1.0)
    }

    pub fn tick(&mut self, stiffness: f32, damping: f32, dt: f32) {
        for (key, eased) in self.values.iter_mut() {
            let target = self.targets.get(key).copied().unwrap_or(eased.value);
            eased.tick(target, stiffness, damping, dt);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hud::hudlog::hex as hex_out;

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
    fn november_2026_is_the_designs_grid() {
        let cells = month_cells(2026, 11);
        assert_eq!(cells.len(), 42, "six weeks");
        assert_eq!((cells[0].month, cells[0].day, cells[0].in_month), (10, 26, false));
        assert_eq!((cells[6].day, cells[6].in_month), (1, true), "the 1st is a Sunday");
        assert_eq!((cells[41].month, cells[41].day), (12, 6));
        assert_eq!(weekday(2026, 11, 27), 4, "the 27th is a Friday");
    }

    #[test]
    fn months_have_as_many_weeks_as_they_need() {
        assert_eq!(month_cells(2027, 2).len(), 28, "Feb 2027 starts on a Monday and fills four weeks");
        assert_eq!(month_cells(2026, 2).len(), 35);
        assert_eq!(days_in_month(2028, 2), 29);
        assert_eq!(days_in_month(2100, 2), 28);
        assert_eq!(add_months(2026, 12, 1), (2027, 1));
        assert_eq!(add_months(2026, 1, -1), (2025, 12));
        assert!(month_cells(2026, 3).iter().all(|d| weekday(d.year, d.month, d.day) == month_cells(2026, 3).iter().position(|e| e == d).unwrap() as u32 % 7));
    }

    #[test]
    fn segments_split_the_track_like_the_specs() {
        // Power.spec.json #19-23: three 112x52 segments in a 348x58 track, padding and gap 3.
        let r = segment_rects([16.0, 179.0, 348.0, 58.0], 3, 3.0, 3.0, 52.0, None);
        assert_eq!(r[0], [19.0, 182.0, 112.0, 52.0]);
        assert_eq!(r[2][0], 249.0);
        // Capture.spec.json #10-11: two columns.
        let r = segment_rects([16.0, 64.0, 348.0, 38.0], 2, 3.0, 3.0, 32.0, None);
        assert_eq!(r[1], [191.5, 67.0, 169.5, 32.0]);
        // SettingsFamiliar #54-56: as wide as their labels.
        let r = segment_rects([758.48, 411.0, 193.52, 34.0], 3, 3.0, 3.0, 28.0, Some(&[54.73, 70.77, 56.02]));
        assert!((r[1][0] - 819.21).abs() < 0.02 && (r[2][0] - 892.98).abs() < 0.02);
    }

    #[test]
    fn steps_and_dividers() {
        assert_eq!(step_of(0, 1), Step::Done);
        assert_eq!(step_of(1, 1), Step::Current);
        assert_eq!(step_of(2, 1), Step::Pending);
        // Bluetooth.spec.json #22: one divider between two 54px rows, 56 in and 12 from the right.
        let d = dividers([16.0, 91.0, 348.0, 109.0], 0.0, &[54.0, 54.0], 56.0, 12.0);
        assert_eq!(d, vec![[72.0, 145.0, 280.0, 1.0]]);
        let rows = radio_rows([16.0, 64.0, 348.0, 128.0], 4.0, 40.0, 3);
        assert_eq!(rows[2], [16.0, 148.0, 348.0, 40.0], "Sound.spec.json #17");
    }

    #[test]
    fn the_topmost_target_wins() {
        let mut hits = HitList::default();
        hits.push("tile", [0.0, 0.0, 100.0, 50.0]);
        hits.push("chip", [10.0, 10.0, 30.0, 30.0]);
        assert_eq!(hits.at((20.0, 20.0)), Some("chip"));
        assert_eq!(hits.at((80.0, 20.0)), Some("tile"));
        assert_eq!(hits.at((200.0, 20.0)), None);
    }
}
