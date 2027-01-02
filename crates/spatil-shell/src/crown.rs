//! The now-playing crown on the orb and the strip it draws out into on hover.

use crate::geom::Point;
use spatil_config::Corner;
use spatil_hud::motion::Eased;
use spatil_hud::motion::Tween;
use spatil_hud::time::{self, curve::{EASE, SETTLES}};
use spatil_hud::render::text::TextRun;
use spatil_hud::text::REGULAR;
use spatil_hud::tone::Tone;
use spatil_hud::widgets::{held_plate, inside, with_alpha};

use crate::{Next, Shell};
use crate::system::{MediaRequest, Request};
use spatil_hud::render::HudRenderer;
use spatil_hud::size::text;

const STRIP_W: f32 = 304.0;
const STRIP_H: f32 = 44.0;
const BUTTON: f32 = 28.0;
const ART: f32 = 32.0;
const ART_ROUND: f32 = 8.0;
const VOLUME_STEP: f64 = 0.05;
/// CSS `line-height: normal` for Noto Sans, in ems.
const NORMAL: f32 = 1.362;

/// Everything the orb shader draws for the crown and its strip, in pixels.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct CrownLook {
    pub crown: [f32; 4],
    pub crown_art: [f32; 4],
    /// alpha, art present, crown radius, art radius
    pub crown_style: [f32; 4],
    pub strip: [f32; 4],
    /// alpha, drop shadow and top highlight, playing, strip radius
    pub strip_style: [f32; 4],
    pub strip_color: [f32; 4],
    pub strip_art: [f32; 4],
    /// pause/play centre, next centre
    pub glyphs: [f32; 4],
    /// x, y, width, played fraction
    pub line: [f32; 4],
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CrownGeometry {
    pub crown: [f32; 4],
    pub crown_art: [f32; 4],
    pub strip: [f32; 4],
    /// The strip's fixed end, at the orb; it grows away from here.
    pub anchor: f32,
    pub grows_left: bool,
    pub art: [f32; 4],
    pub pause: [f32; 4],
    pub next: [f32; 4],
    pub text: [f32; 2],
    pub line: [f32; 3],
    pub in_card: bool,
}

/// The crown sits on the side facing the screen; the strip runs from the orb's
/// centre toward the screen (closed), or over the card's foot up to the orb (card open).
pub fn geometry(corner: Corner, orb: [f32; 4], card: Option<[f32; 4]>) -> CrownGeometry {
    let grows_left = matches!(corner, Corner::TopRight | Corner::BottomRight);
    let s = orb[2] / 56.0;
    let (cx, cy) = (orb[0] + orb[2] * 0.5, orb[1] + orb[3] * 0.5);
    let crown_x = if grows_left { cx - 36.0 * s } else { cx + 25.0 * s };
    let crown = [crown_x, cy - 8.0 * s, 11.0 * s, 16.0 * s];
    let art_x = if grows_left { crown[0] + 2.0 * s } else { crown[0] + crown[2] - 8.0 * s };
    let crown_art = [art_x, cy - 5.0 * s, 6.0 * s, 10.0 * s];
    let y = cy - STRIP_H * 0.5;

    // (x0, x1) of the full strip, and the content box's padding on its left and right.
    let (x0, x1, pad_left, pad_right, line_left, line_right, anchor) = match card {
        None if grows_left => (cx - STRIP_W, cx, STRIP_W - 36.0 - 260.0, 36.0, 22.0, 36.0, cx),
        None => (cx, cx + STRIP_W, 36.0, STRIP_W - 36.0 - 260.0, 36.0, 22.0, cx),
        Some(card) if grows_left => {
            let (x0, x1) = (card[0] + 12.0, orb[0] + 6.0);
            (x0, x1, 6.0, 24.0, 22.0, 24.0, x1)
        }
        Some(card) => {
            let (x0, x1) = (orb[0] + orb[2] - 6.0, card[0] + card[2] - 12.0);
            (x0, x1, 24.0, 6.0, 24.0, 22.0, x0)
        }
    };
    let (left, right) = (x0 + pad_left, x1 - pad_right);
    let button = |x: f32| [x, cy - BUTTON * 0.5, BUTTON, BUTTON];
    let next = button(right - BUTTON);
    let pause = button(right - BUTTON * 2.0 - 10.0);
    let art = [left, cy - ART * 0.5, ART, ART];
    let text_x = left + ART + 10.0;
    CrownGeometry {
        crown,
        crown_art,
        strip: [x0, y, x1 - x0, STRIP_H],
        anchor,
        grows_left,
        art,
        pause,
        next,
        text: [text_x, pause[0] - 10.0 - text_x],
        line: [x0 + line_left, y + STRIP_H - 2.0, (x1 - line_right) - (x0 + line_left)],
        in_card: card.is_some(),
    }
}

impl CrownGeometry {
    /// The strip drawn out by `t` of its full width, from the orb end.
    pub fn strip_at(&self, t: f32) -> [f32; 4] {
        let w = self.strip[2] * t.clamp(0.0, 1.0);
        let x = if self.grows_left { self.anchor - w } else { self.anchor };
        [x, self.strip[1], w, self.strip[3]]
    }

    /// How far the strip must be drawn out before a point at `x` is under it.
    fn reach(&self, x: f32) -> f32 {
        (self.anchor - x).abs() / self.strip[2].max(1.0)
    }
}

/// `.strip{transition:width .38s cubic-bezier(.2,.9,.25,1),opacity .18s}`
/// How long a media key draws the strip out after the last press.
pub const MEDIA_FLASH_MS: f64 = 1500.0;

pub fn flash_active(until: Option<f64>, now: f64) -> bool {
    until.is_some_and(|until| now < until)
}

pub struct CrownRuntime {
    shown: Eased,
    hovered: bool,
    /// What the button went down on.
    pub(crate) held: Option<[f32; 4]>,
    strip: Tween,
    strip_alpha: Tween,
    /// The orb's art texture holds the playing track's cover.
    pub has_art: bool,
    geometry: Option<CrownGeometry>,
    /// A media key draws the strip out, as hover does, until then.
    flash_until: Option<f64>,
}

impl Default for CrownRuntime {
    fn default() -> Self {
        Self {
            shown: Eased::default(),
            hovered: false,
            held: None,
            strip: Tween::new(0.0, time::SLIDE, SETTLES),
            strip_alpha: Tween::new(0.0, time::SLIDE_FADE, EASE),
            has_art: false,
            geometry: None,
            flash_until: None,
        }
    }
}

impl Shell {
    fn crown_strip_rect(&self) -> Option<[f32; 4]> {
        let geometry = self.crown.geometry?;
        (self.crown.strip.value() > 0.05).then(|| geometry.strip_at(self.crown.strip.value()))
    }

    pub fn crown_contains(&self, point: Point) -> bool {
        let Some(geometry) = self.crown.geometry else {
            return false;
        };
        if self.crown.shown.value < 0.5 {
            return false;
        }
        inside(geometry.crown, point) || self.crown_strip_rect().is_some_and(|r| inside(r, point))
    }

    pub fn crown_hover(&mut self, point: Point) {
        self.crown.hovered = self.crown_contains(point) && !self.orb_contains(point);
    }

    /// How much of the card's foot a drawn-out strip (the crown's or Level's) covers, 0..1.
    pub fn foot_covered(&self) -> f32 {
        let crown = match self.crown.geometry {
            Some(g) if g.in_card => self.crown.strip_alpha.value().clamp(0.0, 1.0),
            _ => 0.0,
        };
        crown.max(self.level_covers_foot())
    }

    /// Closes the crown strip at once for Level's, returning the width it was drawn out to.
    pub fn crown_yield_strip(&mut self) -> f32 {
        let width = self.crown_strip_rect().map_or(0.0, |r| r[2]);
        self.crown.strip = Tween::new(0.0, time::SLIDE, SETTLES);
        self.crown.strip_alpha = Tween::new(0.0, time::SLIDE_FADE, EASE);
        width
    }

    pub fn crown_press(&mut self, point: Point) -> bool {
        if !self.crown_contains(point) || self.orb_contains(point) {
            return false;
        }
        let Some(geometry) = self.crown.geometry else {
            return false;
        };
        let strip_open = self.crown.strip.value() > 0.6;
        self.crown.held = [geometry.art, geometry.next, geometry.pause].into_iter().find(|rect| strip_open && inside(*rect, point));
        if strip_open && inside(geometry.art, point) {
            tracing::info!("shell: fly to the playing window (placeholder; not built yet)");
        } else if strip_open && inside(geometry.next, point) {
            self.ask(Request::Media(MediaRequest::Next));
        } else if inside(geometry.crown, point) || (strip_open && inside(geometry.pause, point)) {
            self.ask(Request::Media(MediaRequest::PlayPause));
        }
        true
    }

    /// A media key draws the strip out briefly.
    pub fn flash_crown(&mut self) {
        if self.system.now_playing.is_some() && !self.locked {
            self.crown.flash_until = Some(self.now_ms + MEDIA_FLASH_MS);
        }
    }

    /// The strip is drawn out, or still on its way in.
    pub fn crown_out(&self) -> bool {
        self.crown.strip.value() > 0.01
    }

    pub fn crown_flashing(&self) -> bool {
        flash_active(self.crown.flash_until, self.now_ms)
    }

    pub fn crown_scroll(&mut self, point: Point, steps: f32) -> bool {
        if !self.crown_contains(point) {
            return false;
        }
        self.ask(Request::Media(MediaRequest::Volume(VOLUME_STEP * steps as f64)));
        true
    }

    pub(crate) fn tick_crown(&mut self, dt_ms: f32) -> Next {
        let (stiffness, damping) = (
            self.theme.stiffness,
            self.theme.damping,
        );
        let dt = dt_ms / 1000.0;
        let card_settled = self.orb.open_value() < 0.02 || self.orb.open_value() > 0.98;
        let flashing = flash_active(self.crown.flash_until, self.now_ms) && !self.locked;
        // Level's strip takes the strip slot, and the crown's tab steps back while it is out.
        let level = self.level_strip_out();
        let out = (self.crown.hovered || flashing)
            && self.system.now_playing.is_some()
            && self.banner_rect().is_none()
            && card_settled
            && !level;
        // A banner lies over the side the crown faces, so the crown steps aside for it.
        let visible = self.system.now_playing.is_some() && self.banner_rect().is_none() && !level && self.orb_whole();
        let crown = &mut self.crown;
        let mut moves = crown.shown.tick(visible as u8 as f32, stiffness, damping, dt);
        let target = out as u8 as f32;
        crown.strip.set(target);
        moves |= crown.strip.tick(dt_ms);
        crown.strip_alpha.set(target);
        moves |= crown.strip_alpha.tick(dt_ms);
        let ends = flashing.then_some(self.crown.flash_until).flatten();
        Next::moving(moves).or(Next::at(ends)).or(self.track_moves(out))
    }

    /// The line under the title is a pixel longer.
    fn track_moves(&self, out: bool) -> Next {
        let Some(now) = self.system.now_playing.as_ref().filter(|now| out && now.playing && now.progress < 1.0) else { return Next::Rest };
        let pixels = self.crown.geometry.map_or(0.0, |g| g.line[2]);
        if now.lasts_ms <= 0.0 || pixels < 1.0 { Next::Rest } else { self.after(f64::from(now.lasts_ms / pixels)) }
    }

    pub fn crown_rect(&self) -> Option<[f32; 4]> {
        self.crown.geometry.map(|g| g.crown)
    }

    pub fn crown_report(&self) -> serde_json::Value {
        serde_json::json!({
            "has_art": self.crown.has_art,
            "hovered": self.crown.hovered,
            "strip": self.crown.strip.value(),
            "crown_rect": self.crown.geometry.map(|g| g.crown),
            "buttons": self.crown.geometry.map(|g| [g.art, g.next, g.pause]),
        })
    }

    /// Lays out the crown and strip for the orb shader, and the strip's title and artist.
    pub fn draw_crown(&mut self, hud: &mut HudRenderer) {
        let Some(orb) = self.orb_rect() else {
            self.crown.geometry = None;
            return;
        };
        let orb = orb.to_f32();
        let card = self.card_rect().filter(|_| self.orb.open_value() > 0.98);
        let geometry = geometry(self.orb_corner(), orb, card);
        self.crown.geometry = Some(geometry);

        let shown = self.crown.shown.value.clamp(0.0, 1.0);
        let Some(now) = self.system.now_playing.clone() else {
            if let Some(frame) = self.frame.as_mut() {
                frame.crown.crown_style[0] = 0.0;
                frame.crown.strip_style[0] = 0.0;
            }
            return;
        };
        let s = orb[2] / 56.0;
        let strip_alpha = self.crown.strip_alpha.value().clamp(0.0, 1.0);
        let strip = geometry.strip_at(self.crown.strip.value());
        let (strip_color, raised) = if geometry.in_card {
            (Tone::Strip.rgba(), 0.0)
        } else {
            (Tone::Card.rgba(), 1.0)
        };
        let centre = |r: [f32; 4]| [r[0] + r[2] * 0.5, r[1] + r[3] * 0.5];
        let [pcx, pcy] = centre(geometry.pause);
        let [ncx, ncy] = centre(geometry.next);
        let look = CrownLook {
            crown: geometry.crown,
            crown_art: geometry.crown_art,
            crown_style: [shown, self.crown.has_art as u8 as f32, 4.0 * s, 2.0 * s],
            strip,
            strip_style: [strip_alpha, raised, now.playing as u8 as f32, STRIP_H * 0.5],
            strip_color,
            strip_art: geometry.art,
            glyphs: [pcx, pcy, ncx, ncy],
            line: [geometry.line[0], geometry.line[1], geometry.line[2], now.progress],
        };
        if let Some(frame) = self.frame.as_mut() {
            frame.crown = look;
        }

        if let Some(rect) = self.crown.held.filter(|rect| inside(*rect, self.pointer)) {
            let radius = if rect == geometry.art { ART_ROUND } else { rect[2].min(rect[3]) * 0.5 };
            hud.panels.push(held_plate(rect, radius, strip_alpha));
        }
        let text_alpha = strip_alpha * ((self.crown.strip.value() - geometry.reach(geometry.text[0])) / 0.06).clamp(0.0, 1.0);
        if text_alpha <= 0.01 {
            return;
        }
        let font = self.theme.font.clone();
        let [x, width] = geometry.text;
        let top = geometry.art[1] + (ART - NORMAL * 12.5 - NORMAL * text::LABEL) * 0.5;
        let (title, _) = spatil_hud::text::fit(&now.title, &font, text::ROW, 500, width);
        let (artist, _) = spatil_hud::text::fit(&now.artist, &font, text::LABEL, REGULAR, width);
        let runs = &mut hud.text_runs;
        runs.push(TextRun {
            text: title,
            x,
            y: top,
            size: 12.5,
            weight: 500,
            color: with_alpha(Tone::Text.rgba(), text_alpha),
            tracking: 0.0,
        });
        runs.push(TextRun {
            text: artist,
            x,
            y: top + NORMAL * 12.5,
            size: 11.0,
            weight: REGULAR,
            color: with_alpha(Tone::Quiet.rgba(), text_alpha),
            tracking: 0.0,
        });
    }
}

#[cfg(test)]
#[path = "tests/crown.rs"]
mod tests;
