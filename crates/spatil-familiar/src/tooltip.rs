//! The tooltip beside a tray icon or module, and the HUD's overlay layer it shares with menus and choices.

use crate::geom::{Point, Rect};
use spatil_hud::motion::spring_step;
use spatil_hud::render::panel::{PanelInstance, PanelKind};
use spatil_hud::render::HudRenderer;
use spatil_hud::render::text::TextRun;

use crate::module::ModuleId;
use crate::Familiar;

pub const DWELL_MS: f64 = 450.0;
const PAD_X: f32 = 9.0;
const PAD_Y: f32 = 5.0;
const GAP: f32 = 10.0;
const RADIUS: f32 = 6.0;
const MAX_WIDTH: f32 = 320.0;

#[derive(Default)]
pub struct TooltipRuntime {
    hovered: Option<(ModuleId, f64)>,
    shown: Option<ModuleId>,
    text: String,
    rect: [f32; 4],
    alpha: f32,
    velocity: f32,
}

impl TooltipRuntime {
    pub fn visible(&self) -> bool {
        self.alpha > 0.01 && !self.text.is_empty()
    }

    /// Hovering, and not shown yet.
    pub fn waiting(&self) -> bool {
        self.hovered.as_ref().is_some_and(|(id, _)| self.shown.as_ref() != Some(id))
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

impl Familiar {
    pub fn set_hovered_module(&mut self, module: Option<ModuleId>) {
        let current = self.tooltip.hovered.as_ref().map(|(id, _)| id);
        if current == module.as_ref() {
            return;
        }
        self.tooltip.hovered = module.map(|id| (id, self.now_ms));
    }

    pub fn tick_tooltip(&mut self, dt_ms: f32) {
        if !self.kept_awake() && self.tooltip.hovered.as_ref().is_some_and(|(id, _)| *id == ModuleId::Orb) {
            self.tooltip.hovered = None;
        }
        let dt = dt_ms / 1000.0;
        let font_size = self.theme.font_size;
        let due = self
            .tooltip
            .hovered
            .as_ref()
            .filter(|(_, since)| self.now_ms - since >= DWELL_MS)
            .map(|(id, _)| id.clone());

        if self.tooltip.shown != due {
            self.tooltip.shown = due.clone();
            self.tooltip.text.clear();
            if let Some(id) = &due {
                self.tooltip.text = self.module_tooltip(id);
            }
        } else if due == Some(ModuleId::Orb) {
            // The holders can change while it shows.
            self.tooltip.text = self.module_tooltip(&ModuleId::Orb);
        }

        let target = if self.tooltip.text.is_empty() { 0.0 } else { 1.0 };
        let (alpha, velocity) = spring_step(
            self.tooltip.alpha,
            self.tooltip.velocity,
            target,
            220.0,
            26.0,
            dt,
        );
        self.tooltip.alpha = alpha.clamp(0.0, 1.0);
        self.tooltip.velocity = velocity;

        if !self.tooltip.visible() {
            return;
        }
        let Some(id) = self.tooltip.shown.clone() else {
            return;
        };
        let Some(anchor) = self.module_rect(&id) else {
            return;
        };

        let font = self.theme.font.clone();
        let (fitted, width) = spatil_hud::text::fit(
            &self.tooltip.text,
            &font,
            font_size,
            spatil_hud::text::REGULAR,
            MAX_WIDTH - PAD_X * 2.0,
        );
        if fitted != self.tooltip.text {
            self.tooltip.text = fitted;
        }
        let height = spatil_hud::text::line_height(font_size).ceil() + PAD_Y * 2.0;
        let width = width + PAD_X * 2.0;
        self.tooltip.rect = match self.card_rect() {
            Some(card) => outside(anchor, card, width, height, self.zone),
            None => place(anchor, width, height, self.zone),
        };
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
            "dwell_ms": DWELL_MS as u64,
            "hovered": self.tooltip.hovered.as_ref().map(|(id, _)| id.key()),
            "tooltip": {
                "visible": self.tooltip.visible(),
                "text": self.tooltip.text,
                "rect": self.tooltip.rect,
                "alpha": self.tooltip.alpha,
                "module": self.tooltip.shown.as_ref().map(|id| id.key()),
            },
        })
    }

    fn module_tooltip(&self, id: &ModuleId) -> String {
        if *id == ModuleId::Orb {
            return self.kept_awake_tooltip();
        }
        self.module_names.iter().find(|(m, _)| m == id).map(|(_, text)| text.clone()).unwrap_or_default()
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
        if let Some((panel, run)) = self.tooltip_draw() {
            panels.push(panel);
            runs.push(run);
        }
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

        // Scaled off the orb so the face stays legible at any familiar_size.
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

    pub fn tooltip_draw(&self) -> Option<(PanelInstance, TextRun)> {
        if !self.tooltip.visible() {
            return None;
        }
        let rect = self.tooltip.rect;
        let panel = PanelInstance::new(rect, RADIUS, self.tooltip.alpha, PanelKind::Surface);
        let mut color = spatil_config::parse_hex_color("#F2F4F8");
        color[3] = self.tooltip.alpha;
        let run = TextRun {
            text: self.tooltip.text.clone(),
            x: rect[0] + PAD_X,
            y: rect[1] + PAD_Y,
            size: self.theme.font_size,
            weight: spatil_hud::text::REGULAR,
            color,
            tracking: 0.0,
        };
        Some((panel, run))
    }
}

#[cfg(test)]
#[path = "tests/tooltip.rs"]
mod tests;
