//! The Battery selector.

use spatil_config::Corner;
use spatil_hud::canvas::{Align, Canvas};
use spatil_hud::tone::{Tone, paint};
use spatil_hud::widgets::self;
use spatil_hud::size::{pad, text, width};

use crate::card::{Panel, Target};
use crate::sample::{PowerMode, Source};
use crate::panels::{self, HeadEnd};
use crate::Shell;
use crate::system::Request;

const GAP: f32 = 14.0;
/// The line over the modes, which the panel's own name says without a battery.
const MODE_LABEL: f32 = 15.0 + 8.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Section {
    Head,
    Ring,
    Mode,
    Foot,
}

impl Shell {
    fn battery_live(&self) -> bool {
        self.panel_source(Panel::Battery) != Source::Demo
    }

    /// The chosen segment (none for an unknown profile) and which segments answer; None when
    /// there is no power-profiles daemon, and the section is omitted.
    pub(crate) fn power_modes(&self) -> Option<(Option<usize>, [bool; 3])> {
        if !self.battery_live() {
            return Some((PowerMode::ALL.iter().position(|m| *m == self.demo.power_mode).or(Some(1)), [true; 3]));
        }
        self.system.power.modes
    }

    /// A computer without a battery has power modes all the same.
    fn has_battery(&self) -> bool {
        self.control_data().battery.is_some()
    }

    /// The mode that is on, and what it is called.
    pub(crate) fn power_mode_now(&self) -> Option<(Option<PowerMode>, &'static str)> {
        let mode = self.power_modes()?.0.and_then(|i| PowerMode::ALL.get(i)).copied();
        Some((mode, mode.map_or("Unknown", PowerMode::label)))
    }

    /// What the panel is called; None: there is neither a battery nor a mode, and no way to it.
    pub fn battery_name(&self) -> Option<&'static str> {
        match (self.has_battery(), self.power_modes()) {
            (true, _) => Some("Battery"),
            (false, Some(_)) => Some("Power mode"),
            (false, None) => None,
        }
    }

    fn mode_line(&self) -> Option<&'static str> {
        self.power_modes()?.0.and_then(|i| PowerMode::ALL.get(i)).map(|m| m.line())
    }

    /// The headline and the line under it.
    fn battery_lines(&self) -> (String, String) {
        if !self.battery_live() {
            return (self.demo.battery_left.clone(), self.demo.battery_detail.clone());
        }
        (self.system.power.headline.clone(), self.system.power.detail.clone())
    }

    /// The mode line's height: its wrapped lines at 11.5/1.45.
    fn mode_line_lines(&self) -> usize {
        let Some(line) = self.mode_line() else { return 0 };
        let font = self.theme.font.clone();
        spatil_hud::canvas::layout_flow(&[spatil_hud::canvas::Run::text(line, 400, [1.0; 4])], &font, text::DETAIL, 344.0)
            .last()
            .map_or(1, |f| f.line + 1)
    }

    fn battery_sections(&self) -> Vec<(Section, f32)> {
        let lines = self.mode_line_lines();
        let battery = self.has_battery();
        let label = if battery { MODE_LABEL } else { 0.0 };
        let mode = label + 58.0 + if lines > 0 { 8.0 + 16.675 * lines as f32 } else { 0.0 };
        let mut sections = vec![(Section::Head, 40.0)];
        if battery {
            sections.push((Section::Ring, 76.0));
        }
        if self.power_modes().is_some() {
            sections.push((Section::Mode, mode));
        }
        sections.push((Section::Foot, 56.0));
        sections
    }

    pub fn battery_height(&self) -> f32 {
        panels::height(&self.battery_sections().iter().map(|(_, h)| *h).collect::<Vec<_>>(), GAP)
    }

    pub fn draw_battery(&mut self, c: &mut Canvas, card: [f32; 4], corner: Corner) {
        let x0 = card[0];
        let data = self.control_data();
        for (section, top, _) in panels::place(corner, card, &self.battery_sections(), Section::Foot, GAP) {
            match section {
                Section::Head => self.panel_head(c, x0, top, self.battery_name().unwrap_or("Battery"), HeadEnd::None),
                Section::Ring => {
                    let percent = data.battery.as_ref().map_or(0, |b| b.percent);
                    let ring = [x0 + 20.0, top, 76.0, 76.0];
                    widgets::big_ring(c, "ring", ring, percent as f32 / 100.0, Tone::Card);
                    let label = format!("{percent}%");
                    let w = c.measure(&label, 18.0, 300, 0.0);
                    let (bh, _) = spatil_hud::text::css_box(&c.font, 18.0, 300);
                    c.text("ring.percent", &label, ring[0] + (76.0 - w) * 0.5, ring[1] + (76.0 - bh) * 0.5, 18.0, 300, 0.0, Tone::Text.rgba());
                    let (left, detail) = self.battery_lines();
                    c.text("time.left", &left, x0 + 112.0, top + 18.5, text::TITLE, 500, 0.0, Tone::Text.rgba());
                    c.text("time.detail", &detail, x0 + 112.0, top + 40.5, text::SMALL, 400, 0.0, Tone::Quiet.rgba());
                }
                Section::Mode => {
                    let Some((chosen, available)) = self.power_modes() else { continue };
                    let mut top = top;
                    if data.battery.is_some() {
                        widgets::section_label(c, "mode", x0 + pad::LABEL, top, x0 + 362.0, "Power mode", false, None);
                        top += MODE_LABEL;
                    }
                    let track = [x0 + pad::CARD, top, width::PLATE, 58.0];
                    let segs = widgets::segment_rects(track, 3, 3.0, 3.0, 52.0, None);
                    widgets::segmented(c, "mode", track, 13.0, Tone::Plate, &segs, 10.0, chosen.unwrap_or(usize::MAX), Tone::Chosen);
                    for (i, (mode, r)) in PowerMode::ALL.iter().zip(segs).enumerate() {
                        let (ix, iy) = (r[0] + (r[2] - 17.0) * 0.5, r[1] + 8.0);
                        let color = if !available[i] {
                            widgets::disabled_icon(c, &format!("mode.{i}.icon"), mode.icon(), ix, iy);
                            widgets::TEXT_3
                        } else {
                            let color = if chosen == Some(i) { Tone::Text } else { Tone::Quiet };
                            c.icon_with(&format!("mode.{i}.icon"), mode.icon(), ix, iy, &[(Tone::Bare, color)]);
                            self.card.hits.push(Target::PowerMode(i), r);
                            self.card.hits.round(r, 10.0);
                            color
                        };
                        let w = c.measure(mode.label(), text::DETAIL, 500, 0.0);
                        c.text(&format!("mode.{i}"), mode.label(), r[0] + (r[2] - w) * 0.5, r[1] + 29.0, text::DETAIL, 500, 0.0, paint(color));
                    }
                    if let Some(line) = self.mode_line() {
                        c.paragraph("mode.line", line, x0 + pad::LABEL, top + 66.0, 344.0, text::DETAIL, 400, 16.675, Tone::Quiet.rgba(), Align::Left);
                    }
                }
                Section::Foot => self.draw_foot(c, x0, top, corner, &data.date, false),
            }
        }
    }

    pub fn battery_activate(&mut self, target: Target) {
        match target {
            Target::PowerMode(i) if self.battery_live() => self.ask(Request::PowerMode(i)),
            Target::PowerMode(i) => {
                if let Some(mode) = PowerMode::ALL.get(i) {
                    crate::sample::log(&format!("power mode {}", mode.label()));
                    self.demo.power_mode = *mode;
                }
            }
            _ => {}
        }
    }
}
