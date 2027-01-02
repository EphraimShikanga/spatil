//! Buttons: what they say, how they are made, and where they can be pressed.

use super::{HitList, Rect, centred_text, fill};
use crate::canvas::Canvas;
use crate::size::{corner, pad, text};
use crate::tone::{Edge, Tone};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Style {
    Secondary,
    Accent,
    /// The one thing a panel is for: dark text on white.
    Primary,
    /// The same while it can't be pressed.
    Waits,
    /// No plate; quiet words that brighten under the pointer.
    Text,
    /// A plate in this colour (or none until hovered), around an icon.
    Icon(Option<Tone>),
}

/// How far the edge round a button that is only words goes beside them.
const BESIDE: f32 = 7.0;

/// Room for the edge of a button that is only words.
pub fn beside(rect: Rect) -> Rect {
    [rect[0] - BESIDE, rect[1], rect[2] + 2.0 * BESIDE, rect[3]]
}

#[derive(Debug, Clone, Copy)]
pub struct Button<'a> {
    pub label: &'a str,
    style: Style,
    radius: f32,
    pub size: f32,
    pub weight: u16,
    /// On each side of its words.
    pad: f32,
}

impl<'a> Button<'a> {
    /// In a panel.
    pub const fn new(style: Style, label: &'a str) -> Self {
        Self { label, style, radius: corner::BUTTON, size: text::SMALL, weight: 500, pad: pad::BUTTON }
    }

    /// In a banner.
    pub const fn banner(style: Style, label: &'a str) -> Self {
        Self { radius: corner::BANNER_BUTTON, size: text::ROW, ..Self::new(style, label) }
    }

    /// On a card that asks.
    pub const fn card(style: Style, label: &'a str) -> Self {
        Self { radius: corner::CARD_BUTTON, size: text::CARD, pad: pad::CARD_BUTTON, ..Self::new(style, label) }
    }

    /// Nothing but words.
    pub const fn words(label: &'a str) -> Self {
        Self { radius: corner::WORDS, weight: 400, pad: 0.0, ..Self::new(Style::Text, label) }
    }

    /// Without words: an icon goes on it.
    pub const fn icon(base: Option<Tone>) -> Self {
        Self::new(Style::Icon(base), "")
    }

    pub const fn round(self, radius: f32) -> Self {
        Self { radius, ..self }
    }

    pub const fn size(self, size: f32) -> Self {
        Self { size, ..self }
    }

    pub const fn weight(self, weight: u16) -> Self {
        Self { weight, ..self }
    }

    pub const fn pad(self, pad: f32) -> Self {
        Self { pad, ..self }
    }

    /// For whoever writes its words, as the banner does.
    pub const fn blank(self) -> Self {
        Self { label: "", ..self }
    }

    pub fn is(&self, style: Style) -> bool {
        self.style == style
    }

    /// As wide as its words, with the room beside them.
    pub fn width(&self, c: &Canvas) -> f32 {
        self.width_in(&c.font)
    }

    pub fn width_in(&self, font: &str) -> f32 {
        crate::text::measure_tracked(self.label, font, self.size, self.weight, 0.0) + 2.0 * self.pad
    }

    /// Where its ring goes, and how round that is.
    pub fn ring(&self, rect: Rect) -> (Rect, f32) {
        (if self.style == Style::Text { beside(rect) } else { rect }, self.radius)
    }

    /// Draws it where it can be pressed as `target`, by the pointer and by the keys.
    pub fn place<T: Clone>(&self, c: &mut Canvas, hits: &mut HitList<T>, id: &str, rect: Rect, hover: bool, target: T) {
        self.draw(c, id, rect, hover);
        let (ring, radius) = self.ring(rect);
        hits.push(target, rect);
        hits.round(ring, radius);
    }

    pub fn draw(&self, c: &mut Canvas, id: &str, rect: Rect, hover: bool) {
        let radius = self.radius;
        match self.style {
            Style::Secondary => c.plate(id, rect, radius, fill(Tone::Key, hover)),
            Style::Accent => c.plate(id, rect, radius, fill(Tone::AccentKey, hover)),
            Style::Primary => c.plate(id, rect, radius, fill(Tone::Text, hover)),
            Style::Waits => c.plate(id, rect, radius, Tone::Plate),
            Style::Text => {
                c.hit(id, rect);
                c.edge(beside(rect), radius, Edge::Plain);
            }
            Style::Icon(Some(base)) => c.plate(id, rect, radius, fill(base, hover)),
            Style::Icon(None) if hover => c.plate(id, rect, radius, Tone::Plate),
            Style::Icon(None) => {
                c.hit(id, rect);
                c.edge(rect, radius, Edge::Plain);
            }
        }
        if self.label.is_empty() {
            return;
        }
        centred_text(c, id, self.label, rect, self.size, self.weight, self.ink(hover));
    }

    /// The colour of its words.
    pub fn ink(&self, hover: bool) -> [f32; 4] {
        match self.style {
            Style::Text => fill(Tone::Quiet, hover).rgba(),
            Style::Waits => Tone::QuietOver.rgba(),
            Style::Primary => Tone::DarkInk.rgba(),
            Style::Accent => Tone::on_key(),
            _ => Tone::Text.rgba(),
        }
    }
}
