//! The control centre's selector and destination panels, and what they share.

pub mod bluetooth;
pub mod agent;
pub mod alerts;
pub mod battery;
pub mod calendar;
pub mod map;
pub mod capture;
pub mod session;
pub mod sound;
pub mod windows;

use std::collections::HashMap;

use crate::renderer::orb::Corner;
use crate::hud::canvas::Canvas;
use crate::familiar::card::Target;
use crate::familiar::orb::Eased;
use crate::hud::widgets::{self, Style, hex};
use crate::state::SpatilState;

/// Every panel's padding above its first section and below its last. The gap between
/// sections is the design's own per screen (10, 12 or 14).
pub const PAD: f32 = 12.0;

/// A panel's content height for sections of `heights`, `gap` apart.
pub fn height(heights: &[f32], gap: f32) -> f32 {
    PAD * 2.0 + heights.iter().sum::<f32>() + gap * (heights.len() as f32 - 1.0).max(0.0)
}

/// Each section's top. Bottom corners stack in order from the far edge; top corners put the
/// Foot next to the orb and keep the rest in order (stage 2: the PanelHead stays by the Foot).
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
    /// A text button (12/500 `#9AA3AF`, padding 10, 30 tall).
    Action(&'a str),
    /// A plain label in the same place (the Map's world mode).
    Label(&'a str),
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

impl SpatilState {
    pub(crate) fn hovering(&self, target: &Target) -> bool {
        self.card.hovered.as_ref() == Some(target)
    }

    pub(crate) fn hit_area(&mut self, c: &mut Canvas, id: &str, target: Target, rect: [f32; 4]) {
        c.hit(id, rect);
        self.card.hits.push(target, rect);
    }

    /// A switch whose knob eases; `key` names it across frames.
    pub(crate) fn switch_at(&mut self, c: &mut Canvas, id: &str, key: &str, rect: [f32; 4], on: bool, target: Target) {
        let v = self.card.switches.value(key, on);
        widgets::switch(c, id, rect, v);
        self.card.hits.push(target, rect);
    }

    /// Back, the title (15/600), and the row's end: `PanelHead.dc.html`.
    pub(crate) fn panel_head(&mut self, c: &mut Canvas, x0: f32, top: f32, title: &str, end: HeadEnd) {
        let back = [x0 + 10.0, top + 4.0, 32.0, 32.0];
        let hover = self.hovering(&Target::Back);
        widgets::button(c, "head.back", back, 10.0, Style::Icon(None), "", 0.0, 0, hover);
        c.icon("head.back.icon", "back", x0 + 17.0, top + 11.0);
        self.card.hits.push(Target::Back, back);
        c.text("head.title", title, x0 + 50.0, top + 10.0, 15.0, 600, 0.0, hex("#F2F4F8"));
        match end {
            HeadEnd::None => {}
            HeadEnd::Switch(key, on) => {
                let rect = [x0 + 328.0, top + 10.0, widgets::SWITCH_W, widgets::SWITCH_H];
                self.switch_at(c, "head.switch", key, rect, on, Target::HeadSwitch);
            }
            HeadEnd::DisabledSwitch => {
                let rect = [x0 + 328.0, top + 10.0, widgets::SWITCH_W, widgets::SWITCH_H];
                widgets::switch_disabled(c, "head.switch", rect);
            }
            HeadEnd::Action(label) => {
                let w = c.measure(label, 12.0, 500, 0.0) + 20.0;
                let rect = [x0 + 364.0 - w, top + 5.0, w, 30.0];
                let hover = self.hovering(&Target::HeadAction);
                if hover {
                    c.plate("head.action.hover", rect, 9.0, hex("#1D2128"));
                }
                c.hit("head.action", rect);
                widgets::centred_text(c, "head.action", label, rect, 12.0, 500, widgets::fill("#9AA3AF", hover));
                self.card.hits.push(Target::HeadAction, rect);
            }
            HeadEnd::Label(label) => {
                let w = c.measure(label, 12.0, 500, 0.0) + 20.0;
                let rect = [x0 + 364.0 - w, top + 5.0, w, 30.0];
                c.hit("head.action", rect);
                widgets::centred_text(c, "head.action", label, rect, 12.0, 500, hex("#9AA3AF"));
            }
        }
    }

    /// A right-aligned text button (12/400 `#9AA3AF`, 28 tall) ending at `right`.
    pub(crate) fn text_link(&mut self, c: &mut Canvas, id: &str, label: &str, right: f32, top: f32, target: Target) {
        let w = c.measure(label, 12.0, 400, 0.0);
        let rect = [right - w, top, w, 28.0];
        let hover = self.hovering(&target);
        widgets::button(c, id, rect, 0.0, Style::Text, label, 12.0, 400, hover);
        self.card.hits.push(target, rect);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sections_stack_from_the_far_edge_or_beside_the_orb() {
        let s = [("head", 40.0), ("body", 100.0), ("foot", 56.0)];
        assert_eq!(height(&[40.0, 100.0, 56.0], 12.0), 24.0 + 196.0 + 24.0);
        let b = place(Corner::BottomRight, [0.0, 100.0, 380.0, 244.0], &s, "foot", 12.0);
        assert_eq!(b.iter().map(|(n, y, _)| (*n, *y)).collect::<Vec<_>>(), vec![("head", 112.0), ("body", 164.0), ("foot", 276.0)]);
        let t = place(Corner::TopLeft, [0.0, 12.0, 380.0, 244.0], &s, "foot", 12.0);
        assert_eq!(t[0], ("foot", 24.0, 56.0), "the Foot's orb is the closed orb");
        assert_eq!(t[1].0, "head", "the head stays beside the Foot");
    }
}
