//! The Battery selector (`Power.dc.html`), laid out from `Power.spec.json`.

use crate::renderer::orb::Corner;
use crate::shell::canvas::{Align, Canvas};
use crate::shell::card::Target;
use crate::shell::demo::PowerMode;
use crate::shell::panels::{self, HeadEnd};
use crate::shell::widgets::{self, hex};
use crate::state::SpatilState;

const GAP: f32 = 14.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Section {
    Head,
    Ring,
    Mode,
    Calm,
    Links,
    Foot,
}

impl SpatilState {
    /// The mode line's height: its wrapped lines at 11.5/1.45.
    fn mode_line_lines(&self) -> usize {
        let font = self.config.shell.font.clone();
        crate::shell::canvas::layout_flow(
            &[crate::shell::canvas::Run::text(self.demo.power_mode.line(), 400, [1.0; 4])],
            &font,
            11.5,
            344.0,
        )
        .last()
        .map_or(1, |f| f.line + 1)
    }

    fn calm_lines(&self) -> usize {
        let font = self.config.shell.font.clone();
        let text = "Pause parallax and particles, and render the world at 30 Hz while nothing moves.";
        crate::shell::canvas::layout_flow(&[crate::shell::canvas::Run::text(text, 400, [1.0; 4])], &font, 11.5, 276.0)
            .last()
            .map_or(1, |f| f.line + 1)
    }

    fn battery_sections(&self) -> Vec<(Section, f32)> {
        let mode = 15.0 + 8.0 + 58.0 + 8.0 + 16.675 * self.mode_line_lines() as f32;
        let calm = 12.0 + 18.0 + 2.0 + 16.1 * self.calm_lines() as f32 + 12.0;
        vec![
            (Section::Head, 40.0),
            (Section::Ring, 76.0),
            (Section::Mode, mode),
            (Section::Calm, calm),
            (Section::Links, 28.0),
            (Section::Foot, 56.0),
        ]
    }

    pub fn battery_height(&self) -> f32 {
        panels::height(&self.battery_sections().iter().map(|(_, h)| *h).collect::<Vec<_>>(), GAP)
    }

    pub fn draw_battery(&mut self, c: &mut Canvas, card: [f32; 4], corner: Corner) {
        let x0 = card[0];
        let data = self.control_data();
        for (section, top, h) in panels::place(corner, card, &self.battery_sections(), Section::Foot, GAP) {
            match section {
                Section::Head => self.panel_head(c, x0, top, "Battery", HeadEnd::None),
                Section::Ring => {
                    let percent = data.battery.as_ref().map_or(0, |b| b.percent);
                    let ring = [x0 + 20.0, top, 76.0, 76.0];
                    widgets::big_ring(c, "ring", ring, percent as f32 / 100.0, "#171B22");
                    let label = format!("{percent}%");
                    let w = c.measure(&label, 18.0, 300, 0.0);
                    let (bh, _) = crate::text::css_box(&c.font, 18.0, 300);
                    c.text("ring.percent", &label, ring[0] + (76.0 - w) * 0.5, ring[1] + (76.0 - bh) * 0.5, 18.0, 300, 0.0, hex("#F2F4F8"));
                    let left = self.demo.battery_left.clone();
                    let detail = self.demo.battery_detail.clone();
                    c.text("time.left", &left, x0 + 112.0, top + 18.5, 15.0, 500, 0.0, hex("#F2F4F8"));
                    c.text("time.detail", &detail, x0 + 112.0, top + 40.5, 12.0, 400, 0.0, hex("#9AA3AF"));
                }
                Section::Mode => {
                    widgets::section_label(c, "mode", x0 + 18.0, top, x0 + 362.0, "Power mode", false, None);
                    let track = [x0 + 16.0, top + 23.0, 348.0, 58.0];
                    let segs = widgets::segment_rects(track, 3, 3.0, 3.0, 52.0, None);
                    let chosen = PowerMode::ALL.iter().position(|m| *m == self.demo.power_mode).unwrap_or(1);
                    widgets::segmented(c, "mode", track, 13.0, "#1D2128", &segs, 10.0, chosen, "#2E333B");
                    for (i, (mode, r)) in PowerMode::ALL.iter().zip(segs).enumerate() {
                        let color = if i == chosen { "#F2F4F8" } else { "#9AA3AF" };
                        c.icon_with(&format!("mode.{i}.icon"), mode.icon(), r[0] + (r[2] - 17.0) * 0.5, r[1] + 8.0, &[("currentColor", color)]);
                        let w = c.measure(mode.label(), 11.5, 500, 0.0);
                        c.text(&format!("mode.{i}"), mode.label(), r[0] + (r[2] - w) * 0.5, r[1] + 29.0, 11.5, 500, 0.0, hex(color));
                        self.card.hits.push(Target::PowerMode(i), r);
                    }
                    c.paragraph("mode.line", self.demo.power_mode.line(), x0 + 18.0, top + 89.0, 344.0, 11.5, 400, 16.675, hex("#9AA3AF"), Align::Left);
                }
                Section::Calm => {
                    c.plate("calm.plate", [x0 + 16.0, top, 348.0, h], 14.0, hex("#1D2128"));
                    c.text("calm.title", "Calm world on battery", x0 + 28.0, top + 12.0, 13.0, 500, 0.0, hex("#F2F4F8"));
                    let text = "Pause parallax and particles, and render the world at 30 Hz while nothing moves.";
                    c.paragraph("calm.detail", text, x0 + 28.0, top + 32.0, 276.0, 11.5, 400, 16.1, hex("#9AA3AF"), Align::Left);
                    let on = self.demo.calm_world;
                    self.switch_at(c, "calm.switch", "calm", [x0 + 316.0, top + (h - 20.0) * 0.5, 36.0, 20.0], on, Target::CalmSwitch);
                }
                Section::Links => self.text_link(c, "history", "Battery history", x0 + 360.0, top, Target::BatteryHistory),
                Section::Foot => self.draw_foot(c, x0, top, corner, &data.date, false),
            }
        }
    }

    pub fn battery_activate(&mut self, target: Target) {
        match target {
            Target::PowerMode(i) => {
                if let Some(mode) = PowerMode::ALL.get(i) {
                    crate::shell::demo::log(&format!("power mode {}", mode.label()));
                    self.demo.power_mode = *mode;
                }
            }
            Target::CalmSwitch => {
                self.demo.calm_world = !self.demo.calm_world;
                crate::shell::demo::log(&format!("calm world on battery {}", if self.demo.calm_world { "on" } else { "off" }));
            }
            Target::BatteryHistory => self.card_note("Battery history"),
            _ => {}
        }
    }
}
