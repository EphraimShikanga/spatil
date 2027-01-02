//! What of a panel is in sight when it is taller than its place.

use spatil_config::Corner;
use spatil_hud::canvas::Canvas;
use spatil_hud::motion::spring_to;
use spatil_hud::render::panel::PanelInstance;
use spatil_hud::tone::{Look, Tone};
use spatil_hud::widgets::{with_alpha, with_canvas_alpha};
use spatil_hud::size::LINE;

use crate::card::{Panel, RADIUS, Target};
use crate::geom::Point;
use crate::Shell;

/// Above the first section and below the title's row, and below the orb's row.
const HEAD: f32 = 57.0;
const FOOT: f32 = 73.0;
/// Both, where the orb is in an upper corner.
const BOTH: f32 = 124.0;
/// A card is at least this tall, however small its screen.
const LEAST: f32 = 200.0;
/// One step of the wheel.
const NOTCH: f32 = 42.0;
/// So long after the wheel scrolled, a slider that comes under the pointer doesn't take it.
const WHEEL_MS: f64 = 400.0;
const FADE: f32 = 24.0;
const BAR: f32 = 4.0;
const BAR_LEAST: f32 = 28.0;
/// Round what comes into view.
const ROUND: f32 = 10.0;

#[derive(Default)]
pub struct Scroll {
    at: f32,
    velocity: f32,
    to: f32,
    /// Where the panel's own top is while it is drawn.
    pub(crate) top: f32,
    /// What is asked just now, from the panel's top.
    wanted: Option<(Target, [f32; 2])>,
    brought: Option<Target>,
    /// Frames left to find what should come into view.
    looks: u8,
    drag: Option<Drag>,
    wheel_at: Option<f64>,
}

struct Drag {
    from: f64,
    at: f32,
    /// How far the panel goes for each pixel of the pointer.
    per: f32,
}

/// One part of the card: where the panel's top is while it is drawn, and what shows of it.
pub(crate) struct Pass {
    pub top: f32,
    pub sight: [f32; 4],
}

impl Scroll {
    pub(crate) fn reset(&mut self) {
        *self = Self::default();
    }

    pub(crate) fn wants(&mut self, what: Target, rect: [f32; 4]) {
        self.wanted = Some((what, [rect[1] - self.top, rect[1] - self.top + rect[3]]));
    }

    pub(crate) fn moves(&self) -> bool {
        self.looks > 0 || (self.to - self.at).abs() > 0.05
    }

    pub(crate) fn drags(&self) -> bool {
        self.drag.is_some()
    }

    pub(crate) fn let_go(&mut self) -> bool {
        self.drag.take().is_some()
    }

    fn go(&mut self, to: f32, overflow: f32) {
        self.to = to.clamp(0.0, overflow);
        self.at = self.to;
        self.velocity = 0.0;
    }
}

/// What stays at the card's top and at its bottom.
fn fixed(corner: Corner, panel: Panel) -> [f32; 2] {
    let bottom = matches!(corner, Corner::BottomLeft | Corner::BottomRight);
    match (bottom, panel) {
        (true, Panel::Overview) => [0.0, FOOT],
        (true, _) => [HEAD, FOOT],
        (false, Panel::Overview) => [FOOT, 0.0],
        (false, _) => [BOTH, 0.0],
    }
}

/// How far to scroll so that `[from, to]` shows between the fixed parts; its end if it is too tall.
fn brings(at: f32, [from, to]: [f32; 2], [head, foot]: [f32; 2], height: f32) -> f32 {
    let (above, below) = (head + ROUND, height - foot - ROUND);
    at.min(from - above).max(to - below)
}

impl Shell {
    /// The tallest a card can be on its screen.
    fn card_room(&self) -> f32 {
        (self.zone.h as f32 - self.params.margin * 2.0).max(LEAST)
    }

    /// How tall the card is for a panel.
    pub fn panel_height(&self, panel: Panel) -> f32 {
        self.panel_length(panel).min(self.card_room())
    }

    /// How much of it is out of sight.
    fn overflow(&self, panel: Panel) -> f32 {
        let over = self.panel_length(panel) - self.card_room();
        if over > 0.5 { over } else { 0.0 }
    }

    /// What a panel asks just now, which should be in sight with its buttons.
    pub(crate) fn asks(&self) -> Option<Target> {
        let keys = self.keys_at();
        match self.card.shown {
            _ if self.card.shown != self.card.top() => None,
            // Its buttons are in the question, so it all stays in sight while the keys are on one.
            Panel::Session if matches!(keys, None | Some(Target::SessionCancel | Target::SessionConfirm)) && self.demo.confirm.is_some() => {
                self.demo.confirm.map(Target::SessionRow)
            }
            Panel::Wifi if matches!(keys, None | Some(Target::Password | Target::Cancel | Target::Connect)) && self.card.wifi.expanded.is_some() => {
                self.card.wifi.expanded.clone().map(Target::Network)
            }
            _ => keys.cloned(),
        }
    }

    /// True: it still moves.
    pub(crate) fn tick_scroll(&mut self, dt: f32) -> bool {
        let overflow = self.overflow(self.card.shown);
        let asks = self.asks().filter(|_| overflow > 0.0);
        let (fixed, height) = (fixed(self.orb_corner(), self.card.shown), self.panel_height(self.card.shown));
        let (stiffness, damping, at_once) = (self.theme.stiffness, self.theme.damping, self.theme.still || self.theme.fades);
        let scroll = &mut self.card.scroll;
        if asks != scroll.brought {
            scroll.looks = if asks.is_some() { 3 } else { 0 };
            scroll.brought = asks;
        }
        let looks = scroll.looks > 0;
        if looks {
            scroll.looks -= 1;
            if let Some((_, span)) = scroll.wanted.as_ref().filter(|(what, _)| Some(what) == scroll.brought.as_ref()) {
                scroll.to = brings(scroll.to, *span, fixed, height);
                scroll.looks = 0;
            }
        }
        scroll.to = scroll.to.clamp(0.0, overflow);
        if at_once || scroll.at > overflow {
            scroll.at = scroll.to;
            return looks;
        }
        let moves;
        (scroll.at, scroll.velocity, moves) = spring_to(scroll.at, scroll.velocity, scroll.to, stiffness, damping, dt, 0.05);
        moves || looks
    }

    /// The parts the panel is drawn in when it doesn't fit, the one that scrolls last.
    pub(crate) fn card_passes(&self, corner: Corner, [x, y, w, h]: [f32; 4]) -> Vec<Pass> {
        let overflow = self.overflow(self.card.shown);
        if overflow <= 0.0 {
            return Vec::new();
        }
        let [head, foot] = fixed(corner, self.card.shown);
        let mut passes = vec![
            Pass { top: y, sight: [x, y, w, head] },
            Pass { top: y - overflow, sight: [x, y + h - foot, w, foot] },
            Pass { top: y - self.card.scroll.at.clamp(0.0, overflow), sight: [x, y + head, w, (h - head - foot).max(0.0)] },
        ];
        passes.retain(|pass| pass.sight[3] > 0.0);
        passes
    }

    /// One part: everything outside `sight` is neither seen nor pressed.
    pub(crate) fn begin_pass(&mut self, c: &mut Canvas, pass: &Pass) {
        c.cut(Some(pass.sight));
        self.card.hits.cut(Some(pass.sight));
        self.card.scroll.top = pass.top;
    }

    /// Where it goes on, and how far along it is.
    pub(crate) fn draw_scroll(&mut self, c: &mut Canvas, sight: [f32; 4], whole: [f32; 4]) {
        let [x, y, w, h] = sight;
        let overflow = self.overflow(self.card.shown);
        let at = self.card.scroll.at.clamp(0.0, overflow);
        let card = Tone::Card.rgba();
        let [head, foot] = fixed(self.orb_corner(), self.card.shown);
        // The card's own edge stays as it is.
        let edge = if Look::worn().more { 2.0 } else { 0.0 };
        let end = |part: f32| if part > 0.0 { 0.0 } else { edge };
        for (hidden, top, turn, inside) in [(at, y + end(head), 180.0, head > 0.0), (overflow - at, y + h - FADE - end(foot), 0.0, foot > 0.0)] {
            let shown = (hidden / FADE).clamp(0.0, 1.0);
            if shown <= 0.0 {
                continue;
            }
            let fade = PanelInstance::gradient([x + edge, top, w - 2.0 * edge, FADE], 0.0, turn, with_alpha(card, shown), with_alpha(card, 0.0), [0.0, 1.0]);
            let mut fade = fade;
            fade.color2[3] *= c.alpha;
            c.panel("scroll.fade", "gradient", fade.clipped(whole, RADIUS), None);
            if inside && Look::worn().more {
                let line = if turn > 0.0 { top } else { top + FADE - 1.0 };
                c.plate("scroll.cut", [x + 16.0, line, w - 32.0, LINE], 0.0, with_alpha(Tone::Cut.rgba(), shown));
            }
        }
        let bar = bar(sight, [head, foot], at, overflow);
        let lit = self.card.scroll.drags() || self.hovering(&Target::ScrollBar);
        let ink = if lit { Tone::Text } else { Tone::Quiet }.rgba();
        c.panel("scroll.bar", "plate", PanelInstance::fill(bar, BAR * 0.5, with_canvas_alpha(c, ink)), None);
        self.card.hits.push(Target::ScrollBar, [x + w - 14.0, y, 14.0, h]);
    }

    /// A press on the bar, or where nothing else is: the panel goes with the pointer.
    pub(crate) fn grab_scroll(&mut self, point: Point, on_bar: bool) {
        let overflow = self.overflow(self.card.shown);
        let Some([x, y, w, h]) = self.card.rect.filter(|_| overflow > 0.0) else { return };
        let [head, foot] = fixed(self.orb_corner(), self.card.shown);
        let sight = [x, y + head, w, h - head - foot];
        let mut per = -1.0;
        if on_bar {
            let ends = |at: f32| bar(sight, [head, foot], at, overflow);
            let thumb = ends(self.card.scroll.at);
            per = overflow / (ends(overflow)[1] - ends(0.0)[1]).max(1.0);
            let from = point.y as f32 - thumb[1];
            if !(0.0..=thumb[3]).contains(&from) {
                let to = self.card.scroll.at + (from - thumb[3] * 0.5) * per;
                self.card.scroll.go(to, overflow);
            }
        }
        self.card.scroll.drag = Some(Drag { from: point.y, at: self.card.scroll.at, per });
    }

    pub(crate) fn drag_scroll(&mut self, point: Point) {
        let overflow = self.overflow(self.card.shown);
        if let Some(drag) = self.card.scroll.drag.as_ref() {
            let to = drag.at + (point.y - drag.from) as f32 * drag.per;
            self.card.scroll.go(to, overflow);
        }
    }

    /// True: the wheel was the panel's.
    pub(crate) fn wheel_scroll(&mut self, notches: f32, on_slider: bool) -> bool {
        let overflow = self.overflow(self.card.shown);
        let goes_on = self.card.scroll.wheel_at.is_some_and(|at| self.now_ms - at < WHEEL_MS);
        if overflow <= 0.0 || (on_slider && !goes_on) {
            return false;
        }
        self.card.scroll.wheel_at = Some(self.now_ms);
        let to = self.card.scroll.to - notches * NOTCH;
        self.card.scroll.go(to, overflow);
        true
    }

    pub(crate) fn scroll_report(&self) -> serde_json::Value {
        serde_json::json!({ "at": self.card.scroll.at, "of": self.overflow(self.card.shown) })
    }
}

/// Clear of the card's round corners, where nothing stays above or below.
fn bar([x, y, w, h]: [f32; 4], fixed: [f32; 2], at: f32, overflow: f32) -> [f32; 4] {
    let [above, below] = fixed.map(|part| if part > 0.0 { 4.0 } else { RADIUS * 0.75 });
    let room = h - above - below;
    let long = (room * h / (h + overflow)).max(BAR_LEAST).min(room);
    [x + w - 9.0, y + above + (room - long) * at / overflow.max(1.0), BAR, long]
}

#[cfg(test)]
#[path = "tests/scroll.rs"]
mod tests;
