//! What stands on its own over everything else: a card, a menu or a label, and a key's cap.

use super::{Rect, with_alpha};
use crate::canvas::Canvas;
use crate::render::panel::{PanelInstance, PanelKind};
use crate::render::text::TextRun;
use crate::size::{corner, text};
use crate::text::REGULAR;
use crate::tone::{Edge, Look, Tone};

/// A card with its shadow and its edge.
pub fn surface(c: &mut Canvas, id: &str, rect: Rect, radius: f32) {
    let shadow = PanelInstance::shadow(rect, radius, 0.0, 6.0, 20.0, with_alpha(Tone::Black.rgba(), 0.45));
    c.panel(&format!("{id}.shadow"), "shadow", shadow, None);
    c.plate(id, rect, radius, Tone::Card);
    if Look::worn().more {
        return c.edge(rect, radius, Edge::Plain);
    }
    let ring = with_alpha(Tone::White.rgba(), 0.10);
    c.panel(&format!("{id}.ring"), "outline", PanelInstance::outline(rect, radius, 1.0, ring), None);
}

const CAP_H: f32 = 24.0;

pub fn key_cap_width(c: &Canvas, key: &str) -> f32 {
    (c.measure(key, text::ROW, 600, 0.0) + 16.0).max(CAP_H)
}

/// A key as it is on a keyboard, from `x` and round `middle`. Returns how wide it is.
pub fn key_cap(c: &mut Canvas, id: &str, [x, middle]: [f32; 2], key: &str) -> f32 {
    let wide = key_cap_width(c, key);
    c.plate(&format!("{id}.cap"), [x, middle - CAP_H / 2.0, wide, CAP_H], corner::CAP, Tone::Key);
    let words = c.measure(key, text::ROW, 600, 0.0);
    let (h, _) = crate::text::css_box(&c.font, text::ROW, 600);
    c.text(&format!("{id}.key"), key, x + (wide - words) / 2.0, middle - h / 2.0, text::ROW, 600, 0.0, Tone::Text.rgba());
    wide
}

/// Menus, hints, labels and the row of names: they lie over the HUD, which has no canvas there.
pub struct Overlay<'a> {
    pub panels: &'a mut Vec<PanelInstance>,
    pub runs: &'a mut Vec<TextRun>,
    pub alpha: f32,
}

impl Overlay<'_> {
    pub fn ground(&mut self, rect: Rect, radius: f32) {
        self.panels.push(PanelInstance::new(rect, radius, self.alpha, PanelKind::Surface));
        self.panels.extend(Edge::Plain.round(rect, radius, self.alpha));
    }

    /// Behind the one that is chosen, or under the pointer. `by_keys`: with the keys' ring.
    pub fn chosen(&mut self, rect: Rect, radius: f32, by_keys: bool) {
        self.panels.push(PanelInstance::new(rect, radius, self.alpha, PanelKind::Highlight));
        if by_keys {
            let ring = with_alpha(Tone::AccentLine.rgba(), self.alpha);
            return self.panels.push(PanelInstance::outline(rect, radius, super::ring_size().1, ring));
        }
        self.panels.extend(Edge::Chosen.round(rect, radius, self.alpha));
    }

    /// `ink` as faint as it is, and everything with it.
    pub fn words(&mut self, words: &str, [x, y]: [f32; 2], size: f32, ink: [f32; 4]) {
        let color = with_alpha(ink, self.alpha);
        self.runs.push(TextRun { text: words.to_string(), x, y, size, weight: REGULAR, color, tracking: 0.0 });
    }
}
