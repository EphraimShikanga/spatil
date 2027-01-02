//! The control centre's selector and destination panels, and what they share.

pub mod bluetooth;
pub mod agent;
pub mod alerts;
pub mod battery;
pub mod calendar;
pub mod displays;
pub mod map;
pub mod capture;
pub mod session;
pub mod sound;
pub mod windows;

use spatil_config::Corner;
use spatil_hud::canvas::Canvas;
use spatil_hud::tone::{Edge, Tone};
use spatil_hud::widgets::{self, Button};
use spatil_hud::size::{corner, height, pad, text};

use crate::card::Target;
use crate::Shell;

/// Every panel's padding above its first section and below its last. The gap between
/// sections is the design's own per screen (10, 12 or 14).
pub const PAD: f32 = pad::PANEL;

/// A panel's content height for sections of `heights`, `gap` apart.
pub fn height(heights: &[f32], gap: f32) -> f32 {
    PAD * 2.0 + heights.iter().sum::<f32>() + gap * (heights.len() as f32 - 1.0).max(0.0)
}

/// Each section's top. Bottom corners stack in order from the far edge; top corners put the
/// Foot next to the orb and keep the rest in order, so the PanelHead stays by the Foot.
pub fn place<S: Copy + PartialEq>(corner: Corner, card: [f32; 4], sections: &[(S, f32)], foot: S, gap: f32) -> Vec<(S, f32, f32)> {
    let bottom = matches!(corner, Corner::BottomLeft | Corner::BottomRight);
    let mut order: Vec<(S, f32)> = sections.to_vec();
    if !bottom
        && let Some(i) = order.iter().position(|(s, _)| *s == foot)
    {
        let f = order.remove(i);
        order.insert(0, f);
    }
    let mut y = card[1] + PAD;
    order
        .into_iter()
        .map(|(s, h)| {
            let top = y;
            y += h + gap;
            (s, top, h)
        })
        .collect()
}

/// What sits at the end of a PanelHead's row.
pub enum HeadEnd<'a> {
    None,
    /// A switch, keyed for its eased knob.
    Switch(&'a str, bool),
    /// A switch in the Disabled style: off, 50% opacity, no hover or click.
    DisabledSwitch,
    /// A switch the panel eases itself, and what it does.
    SwitchAt(f32, Target),
    /// A button that is only words.
    Action(&'a str),
    /// A plain label in the same place (the Map's world mode).
    Label(&'a str),
}

/// Round a slider's track and its knob at either end.
pub(crate) fn slider_ring([x, y, w, h]: [f32; 4]) -> [f32; 4] {
    let middle = y + h * 0.5;
    [x - 1.0, middle - 14.0, w + 2.0, 28.0]
}

impl Shell {
    pub(crate) fn hovering(&self, target: &Target) -> bool {
        self.card.hovered.as_ref() == Some(target)
    }

    pub(crate) fn hit_area(&mut self, c: &mut Canvas, id: &str, target: Target, rect: [f32; 4]) {
        c.hit(id, rect);
        self.card.hits.push(target, rect);
    }

    /// A row that can be pressed, with the edge it has with more contrast.
    pub(crate) fn row_area(&mut self, c: &mut Canvas, id: &str, target: Target, rect: [f32; 4], chosen: bool) {
        self.hit_area(c, id, target, rect);
        widgets::row_edge(c, rect, if chosen { Edge::Chosen } else { Edge::Plain });
    }

    /// A button, drawn where it can be pressed as `target`.
    pub(crate) fn button(&mut self, c: &mut Canvas, id: &str, button: Button, rect: [f32; 4], target: Target) {
        let hover = self.hovering(&target);
        button.place(c, &mut self.card.hits, id, rect, hover, target);
    }

    /// A switch whose knob eases; `key` names it across frames.
    pub(crate) fn switch_at(&mut self, c: &mut Canvas, id: &str, key: &str, rect: [f32; 4], on: bool, target: Target) {
        let v = self.card.switches.value(key, on);
        widgets::switch(c, id, rect, v);
        self.card.hits.push(target, rect);
    }

    /// Back, the title (15/600), and the row's end.
    pub(crate) fn panel_head(&mut self, c: &mut Canvas, x0: f32, top: f32, title: &str, end: HeadEnd) {
        let back = [x0 + 10.0, top + 4.0, 32.0, 32.0];
        // The title is part of the button.
        let whole = [back[0], back[1], 40.0 + c.measure(title, text::TITLE, 600, 0.0) + 12.0, back[3]];
        c.hit("head.back", back);
        if self.hovering(&Target::Back) {
            c.plate("head.back.hover", whole, 10.0, Tone::Plate);
        } else {
            c.edge(whole, 10.0, Edge::Plain);
        }
        c.icon("head.back.icon", "back", x0 + 17.0, top + 11.0);
        self.card.hits.push(Target::Back, whole);
        self.card.hits.round(whole, 10.0);
        c.text("head.title", title, x0 + 50.0, top + 10.0, text::TITLE, 600, 0.0, Tone::Text.rgba());
        match end {
            HeadEnd::None => {}
            HeadEnd::Switch(key, on) => {
                let rect = [x0 + 328.0, top + 10.0, widgets::SWITCH_W, widgets::SWITCH_H];
                self.switch_at(c, "head.switch", key, rect, on, Target::HeadSwitch);
            }
            HeadEnd::SwitchAt(value, target) => {
                let rect = [x0 + 328.0, top + 10.0, widgets::SWITCH_W, widgets::SWITCH_H];
                widgets::switch(c, "head.switch", rect, value);
                self.card.hits.push(target, rect);
            }
            HeadEnd::DisabledSwitch => {
                let rect = [x0 + 328.0, top + 10.0, widgets::SWITCH_W, widgets::SWITCH_H];
                widgets::switch_disabled(c, "head.switch", rect);
            }
            HeadEnd::Action(label) => {
                let w = c.measure(label, text::SMALL, 500, 0.0) + 20.0;
                let rect = [x0 + 364.0 - w, top + 5.0, w, height::BUTTON];
                let hover = self.hovering(&Target::HeadAction);
                if hover {
                    c.plate("head.action.hover", rect, corner::BUTTON, Tone::Plate);
                } else {
                    c.edge(rect, corner::BUTTON, Edge::Plain);
                }
                c.hit("head.action", rect);
                widgets::centred_text(c, "head.action", label, rect, text::SMALL, 500, widgets::fill(Tone::Quiet, hover).rgba());
                self.card.hits.push(Target::HeadAction, rect);
                self.card.hits.round(rect, corner::BUTTON);
            }
            HeadEnd::Label(label) => {
                let w = c.measure(label, text::SMALL, 500, 0.0) + 20.0;
                let rect = [x0 + 364.0 - w, top + 5.0, w, height::BUTTON];
                c.hit("head.action", rect);
                widgets::centred_text(c, "head.action", label, rect, text::SMALL, 500, Tone::Quiet.rgba());
            }
        }
    }

    /// A button that is only words, ending at `right`.
    pub(crate) fn text_link(&mut self, c: &mut Canvas, id: &str, label: &str, right: f32, top: f32, target: Target) {
        let button = Button::words(label);
        let w = button.width(c);
        self.button(c, id, button, [right - w, top, w, height::WORDS], target);
    }
}

#[cfg(test)]
#[path = "tests/panels.rs"]
mod tests;
