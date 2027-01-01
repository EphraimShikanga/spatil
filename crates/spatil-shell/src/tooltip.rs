//! The orb's label, the tooltip beside a tray icon, and the HUD's overlay layer it shares with menus and choices.

use crate::geom::{Point, Rect};
use spatil_hud::motion::{UNSEEN, spring_to};
use spatil_hud::render::panel::{PanelInstance, PanelKind};
use spatil_hud::render::HudRenderer;
use spatil_hud::render::text::TextRun;
use spatil_hud::tone::{Edge, Tone};

use crate::module::ModuleId;
use crate::{Next, Shell};
use crate::signs::{IN_A_LINE, Mark};

const PAD_X: f32 = 9.0;
const PAD_Y: f32 = 5.0;
const GAP: f32 = 10.0;
const RADIUS: f32 = 6.0;
const MAX_WIDTH: f32 = 320.0;
/// The orb's label: its own padding, a line, and from a sign to its words.
const LABEL_PAD: [f32; 2] = [13.0, 9.0];
const LINE: f32 = 23.0;
const TO_WORDS: f32 = 9.0;
const LABEL_RADIUS: f32 = 12.0;
/// Clear of the tab that music puts on the orb's side.
const LABEL_GAP: f32 = 14.0;

#[derive(Default)]
pub struct TooltipRuntime {
    hovered: Option<(ModuleId, f64)>,
    shown: Option<ModuleId>,
    /// With a sign each in the orb's label.
    lines: Vec<(Option<Mark>, String)>,
    rect: [f32; 4],
    alpha: f32,
    velocity: f32,
}

impl TooltipRuntime {
    pub fn visible(&self) -> bool {
        self.alpha > 0.01 && !self.lines.is_empty()
    }

    #[cfg(test)]
    pub fn lines(&self) -> &[(Option<Mark>, String)] {
        &self.lines
    }

    #[cfg(test)]
    pub fn rect(&self) -> [f32; 4] {
        self.rect
    }
}

/// Places the tooltip beside `anchor`, kept inside `zone`.
fn place(anchor: [f32; 4], width: f32, height: f32, zone: Rect) -> [f32; 4] {
    let (zx, zy) = (zone.x as f32, zone.y as f32);
    let (zw, zh) = (zone.w as f32, zone.h as f32);
    let centre_y = anchor[1] + anchor[3] * 0.5 - height * 0.5;

    // Prefer the side with more room, so a corner-anchored orb reads inward.
    let left_room = anchor[0] - zx;
    let right_room = (zx + zw) - (anchor[0] + anchor[2]);
    let x = if right_room >= width + GAP || right_room >= left_room {
        anchor[0] + anchor[2] + GAP
    } else {
        anchor[0] - GAP - width
    };

    [
        x.clamp(zx, (zx + zw - width).max(zx)),
        centre_y.clamp(zy, (zy + zh - height).max(zy)),
        width,
        height,
    ]
}

/// The orb's label beside it, towards the screen: level with one line, and growing away from the edge with more.
fn beside(orb: [f32; 4], width: f32, height: f32, zone: Rect) -> [f32; 4] {
    let mut out = place(orb, width, height, zone);
    let (left, middle) = (orb[0] - zone.x as f32, zone.y as f32 + zone.h as f32 * 0.5);
    let on_the_right = left + orb[2] * 0.5 > zone.w as f32 * 0.5;
    out[0] = if on_the_right { orb[0] - LABEL_GAP - width } else { orb[0] + orb[2] + LABEL_GAP };
    if height > orb[3] {
        out[1] = if orb[1] + orb[3] * 0.5 > middle { orb[1] + orb[3] - height } else { orb[1] };
    }
    out
}

/// Places the tooltip beyond whichever edge of `card` is nearer `anchor`, centred on the
/// anchor, so it never lands on the card's own text.
pub fn outside(anchor: [f32; 4], card: [f32; 4], width: f32, height: f32, zone: Rect) -> [f32; 4] {
    let (zx, zy) = (zone.x as f32, zone.y as f32);
    let (zw, zh) = (zone.w as f32, zone.h as f32);
    let anchor_y = anchor[1] + anchor[3] * 0.5;
    let above = anchor_y - card[1] < card[1] + card[3] - anchor_y;
    let y = if above { card[1] - GAP - height } else { card[1] + card[3] + GAP };
    let x = anchor[0] + anchor[2] * 0.5 - width * 0.5;
    [
        x.clamp(zx, (zx + zw - width).max(zx)),
        y.clamp(zy, (zy + zh - height).max(zy)),
        width,
        height,
    ]
}

impl Shell {
    pub fn set_hovered_module(&mut self, module: Option<ModuleId>) {
        let current = self.tooltip.hovered.as_ref().map(|(id, _)| id);
        if current == module.as_ref() {
            return;
        }
        self.tooltip.hovered = module.map(|id| (id, self.now_ms));
    }

    /// The pointer is on something that has a label, and something else is where it would be.
    fn label_is_blocked(&self) -> bool {
        self.tooltip.hovered.as_ref().is_some_and(|(id, _)| *id == ModuleId::Orb) && !self.label_has_room()
    }

    /// Hovering, and not shown yet.
    pub(crate) fn label_waits(&self) -> bool {
        self.tooltip.hovered.as_ref().is_some_and(|(id, _)| self.tooltip.shown.as_ref() != Some(id)) && !self.label_is_blocked()
    }

    pub fn tick_tooltip(&mut self, dt_ms: f32) -> Next {
        let dt = dt_ms / 1000.0;
        let blocked = self.label_is_blocked();
        // Its time begins when there is room, or it would jump out as a message goes.
        if let Some((_, since)) = self.tooltip.hovered.as_mut().filter(|_| blocked) {
            *since = self.now_ms;
        }
        let font_size = self.theme.font_size;
        let due = self
            .tooltip
            .hovered
            .as_ref()
            .filter(|(_, since)| !blocked && self.now_ms - since >= self.theme.label_ms as f64)
            .map(|(id, _)| id.clone());
        let now = match &due {
            Some(ModuleId::Orb) => {
                let room = MAX_WIDTH - LABEL_PAD[0] * 2.0 - IN_A_LINE - TO_WORDS;
                let line = |sign: &crate::signs::Sign| (Some(sign.mark), sign.line(&self.theme.font, font_size, room));
                self.signs().iter().flat_map(|sign| std::iter::once(line(sign)).chain(sign.more.clone().map(|more| (None, more)))).collect()
            }
            Some(id) => self.module_tooltip(id).filter(|text| !text.is_empty()).map(|text| (None, text)).into_iter().collect(),
            None => Vec::new(),
        };
        // What it said stays while it fades.
        let target = !now.is_empty() as u8 as f32;
        if !now.is_empty() {
            (self.tooltip.shown, self.tooltip.lines) = (due, now);
        }
        let (alpha, velocity, moves) = spring_to(self.tooltip.alpha, self.tooltip.velocity, target, 220.0, 26.0, dt, UNSEEN);
        let shows = self.tooltip.hovered.as_ref().map(|(_, since)| since + f64::from(self.theme.label_ms)).filter(|at| !blocked && *at > self.now_ms);
        let next = Next::moving(moves).or(Next::at(shows));
        self.tooltip.alpha = alpha.clamp(0.0, 1.0);
        self.tooltip.velocity = velocity;

        if !self.tooltip.visible() {
            return next;
        }
        let Some(id) = self.tooltip.shown.clone() else {
            return next;
        };
        let Some(anchor) = self.module_rect(&id) else {
            return next;
        };

        let font = self.theme.font.clone();
        let orb = id == ModuleId::Orb;
        let (pad, before) = if orb { (LABEL_PAD, IN_A_LINE + TO_WORDS) } else { ([PAD_X, PAD_Y], 0.0) };
        let mut widest: f32 = 0.0;
        for (_, text) in &mut self.tooltip.lines {
            let room = MAX_WIDTH - pad[0] * 2.0 - before;
            let (fitted, width) = spatil_hud::text::fit(text, &font, font_size, spatil_hud::text::REGULAR, room);
            *text = fitted;
            widest = widest.max(width);
        }
        let line = if orb { LINE } else { spatil_hud::text::line_height(font_size).ceil() };
        let height = line * self.tooltip.lines.len() as f32 + pad[1] * 2.0;
        let width = widest + before + pad[0] * 2.0;
        self.tooltip.rect = match self.card_rect() {
            _ if orb => beside(anchor, width, height, self.zone),
            Some(card) => outside(anchor, card, width, height, self.zone),
            None => place(anchor, width, height, self.zone),
        };
        next
    }

    /// The HUD text and tooltip as drawn; the host adds its modules.
    pub fn text_report(&self, hud: &HudRenderer) -> serde_json::Value {
        let (glyphs, atlas_glyphs, atlas_resets, fonts_ready) = hud.text_report();
        serde_json::json!({
            "fonts_ready": fonts_ready,
            "font": self.theme.font,
            "font_size": self.theme.font_size,
            "clock": if self.params.digits { "digital" } else { "analog" },
            "glyphs": glyphs,
            "atlas_glyphs": atlas_glyphs,
            "atlas_resets": atlas_resets,
            "runs": hud.text_runs.len(),
            "dwell_ms": self.theme.label_ms as u64,
            "hovered": self.tooltip.hovered.as_ref().map(|(id, _)| id.key()),
            "tooltip": {
                "visible": self.tooltip.visible(),
                "text": self.tooltip.lines.iter().map(|(_, text)| text.as_str()).collect::<Vec<_>>().join("\n"),
                "rect": self.tooltip.rect,
                "alpha": self.tooltip.alpha,
                "module": self.tooltip.shown.as_ref().map(|id| id.key()),
            },
        })
    }

    fn module_tooltip(&self, id: &ModuleId) -> Option<String> {
        self.module_names.iter().find(|(m, _)| m == id).map(|(_, text)| text.clone())
    }

    /// The module drawn under `point`.
    pub fn module_at(&self, point: Point) -> Option<ModuleId> {
        let (x, y) = (point.x as f32, point.y as f32);
        self.module_slots
            .iter()
            .find(|(_, r)| x >= r[0] && x < r[0] + r[2] && y >= r[1] && y < r[1] + r[3])
            .map(|(id, _)| id.clone())
    }

    pub fn module_rect(&self, id: &ModuleId) -> Option<[f32; 4]> {
        if *id == ModuleId::Orb {
            return self.orb_rect().map(|r| r.to_f32());
        }
        self.module_slots
            .iter()
            .find(|(slot, _)| slot == id)
            .map(|(_, rect)| *rect)
    }

    /// Rebuilds the overlay layer (tooltip, menus, choices) and adds the clock digits to the base layer.
    pub fn publish_hud_text(&mut self, hud: &mut HudRenderer) {
        if let Some(run) = self.clock_digits() {
            hud.text_runs.push(run);
        }
        let mut panels = std::mem::take(&mut hud.overlay_panels);
        let mut runs = std::mem::take(&mut hud.overlay_runs);
        panels.clear();
        runs.clear();
        self.tooltip_draw(&mut panels, &mut runs);
        self.menu_draw(&mut panels, &mut runs);
        self.chooser_draw(&mut panels, &mut runs);
        hud.overlay_panels = panels;
        hud.overlay_runs = runs;
    }

    pub(crate) fn clock_digits(&self) -> Option<TextRun> {
        if !self.params.digits {
            return None;
        }
        let frame = self.frame.as_ref()?;
        let secs = frame.seconds_of_day as u32;
        let text = format!("{:02}:{:02}", (secs / 3600) % 24, (secs / 60) % 60);

        // Scaled off the orb so the face stays legible at any orb_size.
        let size = (frame.rect[2] * 0.26).clamp(8.0, 40.0);
        let font = &self.theme.font;
        let width = spatil_hud::text::measure(&text, font, size, spatil_hud::text::REGULAR);
        let mut color = self.params.accent_color;
        color[3] = (1.0 - frame.ambient * 0.45) * frame.small[0];
        Some(TextRun {
            x: frame.rect[0] + (frame.rect[2] - width) * 0.5,
            y: frame.rect[1] + (frame.rect[3] - spatil_hud::text::line_height(size)) * 0.5,
            text,
            size,
            weight: spatil_hud::text::REGULAR,
            color,
            tracking: 0.0,
        })
    }

    fn tooltip_draw(&self, panels: &mut Vec<PanelInstance>, runs: &mut Vec<TextRun>) {
        if !self.tooltip.visible() {
            return;
        }
        let (rect, alpha) = (self.tooltip.rect, self.tooltip.alpha);
        let orb = self.tooltip.shown == Some(ModuleId::Orb);
        let (pad, line, radius) = if orb { (LABEL_PAD, LINE, LABEL_RADIUS) } else { ([PAD_X, PAD_Y], 0.0, RADIUS) };
        panels.push(PanelInstance::new(rect, radius, alpha, PanelKind::Surface));
        panels.extend(Edge::Plain.round(rect, radius, alpha));
        let mut color = Tone::Text.rgba();
        color[3] = alpha;
        let size = self.theme.font_size;
        let drop = if orb { (LINE - spatil_hud::text::line_height(size)) * 0.5 } else { 0.0 };
        for (i, (mark, text)) in self.tooltip.lines.iter().enumerate() {
            let (mut x, y) = (rect[0] + pad[0], rect[1] + pad[1] + line * i as f32);
            if let Some(mark) = mark {
                let mark = self.mark(*mark, [x + IN_A_LINE * 0.5, y + LINE * 0.5 + 1.0], IN_A_LINE);
                panels.extend(mark.into_iter().map(|panel| panel.alpha(alpha)));
            }
            if orb {
                x += IN_A_LINE + TO_WORDS;
            }
            runs.push(TextRun { text: text.clone(), x, y: y + drop, size, weight: spatil_hud::text::REGULAR, color, tracking: 0.0 });
        }
    }
}

#[cfg(test)]
#[path = "tests/tooltip.rs"]
mod tests;
