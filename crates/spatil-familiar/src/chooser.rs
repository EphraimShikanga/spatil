//! A row of names in the middle of the screen, to choose from while a key is held, or one line that hints.

use spatil_config::parse_hex_color;
use spatil_hud::motion::Eased;
use spatil_hud::render::panel::{PanelInstance, PanelKind};
use spatil_hud::render::text::TextRun;
use spatil_hud::text::{REGULAR, line_height, measure};

use crate::Familiar;

const HINT_MS: f64 = 2200.0;
const PAD_X: f32 = 14.0;
const PAD_Y: f32 = 9.0;
/// Around each name.
const CELL_X: f32 = 14.0;
const RADIUS: f32 = 10.0;
const CELL_RADIUS: f32 = 6.0;
/// The most of the screen's width the row takes; the rest of the names wait beyond its ends.
const WIDEST: f32 = 0.8;
const QUIET: f32 = 0.55;
/// Between a low hint and the bottom of the screen.
const LOW: f32 = 56.0;

#[derive(Default)]
pub struct Chooser {
    names: Vec<String>,
    chosen: Option<usize>,
    open: bool,
    /// When the hint goes, in the clock's milliseconds.
    until: Option<f64>,
    /// The hint is near the bottom, out of the way of what you're doing.
    low: bool,
    alpha: Eased,
}

/// The top edge of a row this high, in a zone from `top`.
fn row_top(top: f32, zone: f32, height: f32, low: bool) -> f32 {
    let middle = (zone - height) / 2.0;
    (top + if low { (zone - height - LOW).max(middle) } else { middle }).round()
}

/// The names around `chosen` that fit in `room`.
fn in_sight(widths: &[f32], chosen: usize, room: f32) -> std::ops::Range<usize> {
    let chosen = chosen.min(widths.len().saturating_sub(1));
    let (mut from, mut to) = (chosen, (chosen + 1).min(widths.len()));
    let mut taken: f32 = widths[from..to].iter().sum();
    loop {
        let after = widths.get(to).filter(|w| taken + **w <= room);
        if let Some(w) = after {
            taken += w;
            to += 1;
        }
        let before = from.checked_sub(1).map(|i| widths[i]).filter(|w| taken + w <= room);
        if let Some(w) = before {
            taken += w;
            from -= 1;
        }
        if after.is_none() && before.is_none() {
            return from..to;
        }
    }
}

impl Familiar {
    pub fn show_choice(&mut self, names: Vec<String>, chosen: usize) {
        self.chooser.names = names;
        (self.chooser.chosen, self.chooser.open, self.chooser.until) = (Some(chosen), true, None);
        self.chooser.low = false;
    }

    pub fn hide_choice(&mut self) {
        if self.chooser.chosen.is_some() {
            self.chooser.open = false;
        }
    }

    pub fn show_hint(&mut self, text: &str) {
        self.chooser.names = vec![text.to_string()];
        (self.chooser.chosen, self.chooser.open, self.chooser.low) = (None, true, false);
        self.chooser.until = Some(self.now_ms + HINT_MS);
    }

    /// One nobody asked for, over a window that has just come up: near the bottom of the screen.
    pub fn show_low_hint(&mut self, text: &str) {
        self.show_hint(text);
        self.chooser.low = true;
    }

    pub fn hide_hint(&mut self) {
        if self.chooser.chosen.is_none() {
            (self.chooser.open, self.chooser.until) = (false, None);
        }
    }

    /// Whether the row of names is open.
    pub fn choosing(&self) -> bool {
        self.chooser.open && self.chooser.chosen.is_some()
    }

    pub fn tick_chooser(&mut self, dt_ms: f32) {
        if self.chooser.until.is_some_and(|until| self.now_ms >= until) {
            (self.chooser.open, self.chooser.until) = (false, None);
        }
        let target = if self.chooser.open && !self.locked && !self.drawer.is_open() { 1.0 } else { 0.0 };
        self.chooser.alpha.tick(target, 420.0, 40.0, dt_ms / 1000.0);
    }

    pub(crate) fn chooser_draw(&self, panels: &mut Vec<PanelInstance>, runs: &mut Vec<TextRun>) {
        let chooser = &self.chooser;
        let alpha = chooser.alpha.value.clamp(0.0, 1.0);
        if alpha < 0.01 || chooser.names.is_empty() {
            return;
        }
        let (font, size) = (&self.theme.font, self.theme.font_size + 2.0);
        let widths: Vec<f32> = chooser.names.iter().map(|n| measure(n, font, size, REGULAR) + CELL_X * 2.0).collect();
        let (zone_x, zone_w) = (self.zone.x as f32, self.zone.w as f32);
        let sight = in_sight(&widths, chooser.chosen.unwrap_or(0), zone_w * WIDEST);
        let row: f32 = widths[sight.clone()].iter().sum();
        let line = line_height(size).ceil();
        let (width, height) = (row + PAD_X * 2.0, line + PAD_Y * 4.0);
        let x = (zone_x + (zone_w - width) / 2.0).round();
        let y = row_top(self.zone.y as f32, self.zone.h as f32, height, chooser.low);
        panels.push(PanelInstance::new([x, y, width, height], RADIUS, alpha, PanelKind::Surface));
        let mut at = x + PAD_X;
        for index in sight {
            let chosen = chooser.chosen == Some(index);
            if chosen {
                let cell = [at, y + PAD_Y, widths[index], line + PAD_Y * 2.0];
                panels.push(PanelInstance::new(cell, CELL_RADIUS, alpha, PanelKind::Highlight));
            }
            let mut color = parse_hex_color("#F2F4F8");
            color[3] = if chosen || chooser.chosen.is_none() { alpha } else { alpha * QUIET };
            runs.push(TextRun {
                text: chooser.names[index].clone(),
                x: at + CELL_X,
                y: y + PAD_Y * 2.0,
                size,
                weight: REGULAR,
                color,
                tracking: 0.0,
            });
            at += widths[index];
        }
    }

    /// The names or the hint on show, for scripts.
    pub fn chooser_report(&self) -> serde_json::Value {
        if !self.chooser.open {
            return serde_json::Value::Null;
        }
        serde_json::json!({ "names": self.chooser.names, "chosen": self.chooser.chosen })
    }
}

#[cfg(test)]
#[path = "tests/chooser.rs"]
mod tests;
