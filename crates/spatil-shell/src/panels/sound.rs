//! The Sound selector.

use spatil_config::Corner;
use spatil_hud::canvas::{Align, Canvas, Run};
use spatil_hud::render::panel::PanelInstance;
use spatil_hud::tone::{Edge, Tone, paint};
use spatil_hud::widgets::{self, over};
use spatil_hud::size::{corner, height, pad, text, width};

use crate::card::{Slider, Target};
use crate::card::Panel;
use crate::level::{microphone, percent};
use crate::sample::{SoundApp, Source};
use crate::panels::{self, HeadEnd};
use crate::Shell;
use crate::system::{Request, Sound};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Section {
    Head,
    Outputs,
    Volume,
    Spatial,
    Apps,
    Input,
    Absent,
    Foot,
}

/// The top-down diagram's shapes in its own 324x112 box, drawn over the spatial plate.
/// Labels are HUD text; see `draw_sound`.
pub fn diagram_svg(apps: &[SoundApp]) -> String {
    let mut s = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="324" height="112" viewBox="0 0 324 112"><rect width="324" height="112" fill="{plate}"/><path d="M122 104a40 40 0 0 1 80 0M87 104a75 75 0 0 1 150 0M52 104a110 110 0 0 1 220 0" fill="none" stroke="rgba(255,255,255,0.08)" stroke-width="1"/><line x1="162" y1="104" x2="162" y2="0" stroke="rgba(255,255,255,0.05)"/><circle cx="162" cy="104" r="6" fill="{key}" stroke="{quiet}" stroke-width="1.2"/><path d="M159 99.5h6" stroke="{quiet}" stroke-width="1.2" stroke-linecap="round"/>"#,
        plate = Tone::Plate,
        key = Tone::Key,
        quiet = Tone::Quiet,
    );
    for app in apps {
        let fill = if app.near { Tone::Text } else { Tone::Dim };
        s.push_str(&format!(r#"<circle cx="{}" cy="{}" r="{}" fill="{fill}"/>"#, app.dot[0], app.dot[1], app.radius));
    }
    s.push_str("</svg>");
    s
}

impl Shell {
    /// What the selector lists: the system's, or the demo's.
    fn sound_listing(&self) -> Sound {
        match self.panel_source(Panel::Sound) {
            Source::Live => self.system.sound.clone(),
            _ => Sound {
                outputs: self.demo.outputs.clone(),
                chosen: Some(self.demo.output),
                apps: self.demo.apps.iter().map(|a| (a.name.clone(), a.volume)).collect(),
                input: Some(self.demo.input.clone()),
            },
        }
    }

    pub(crate) fn sound_output_name(&self, i: usize) -> Option<String> {
        self.sound_listing().outputs.get(i).map(|output| output.name.clone())
    }

    pub(crate) fn sound_app_name(&self, i: usize) -> Option<String> {
        self.sound_listing().apps.get(i).map(|(app, _)| app.clone())
    }

    fn sound_sections(&self) -> Vec<(Section, f32)> {
        if self.panel_source(Panel::Sound) == Source::Absent {
            return vec![(Section::Head, 40.0), (Section::Absent, widgets::EMPTY_ROW), (Section::Foot, 56.0)];
        }
        let listing = self.sound_listing();
        let apps = listing.apps.len() as f32;
        let mut s = vec![
            (Section::Head, 40.0),
            (Section::Outputs, 8.0 + 40.0 * listing.outputs.len() as f32),
            (Section::Volume, 34.0),
            (Section::Spatial, 179.0),
        ];
        if !listing.apps.is_empty() {
            s.push((Section::Apps, 32.0 * apps + 2.0 * (apps - 1.0).max(0.0)));
        }
        if listing.input.is_some() {
            s.push((Section::Input, 42.0));
        }
        s.push((Section::Foot, 56.0));
        s
    }

    pub fn sound_height(&self) -> f32 {
        panels::height(&self.sound_sections().iter().map(|(_, h)| *h).collect::<Vec<_>>(), 12.0)
    }

    pub fn draw_sound(&mut self, c: &mut Canvas, card: [f32; 4], corner: Corner) {
        let x0 = card[0];
        let data = self.control_data();
        let listing = self.sound_listing();
        for (section, top, h) in panels::place(corner, card, &self.sound_sections(), Section::Foot, 12.0) {
            match section {
                Section::Head => self.panel_head(c, x0, top, "Sound", HeadEnd::None),
                Section::Outputs => {
                    widgets::bed(c, "outputs.group", x0, top, h);
                    let rows = widgets::radio_rows([x0 + pad::CARD, top, width::PLATE, h], 4.0, 40.0, listing.outputs.len());
                    for (i, row) in rows.into_iter().enumerate() {
                        let output = &listing.outputs[i];
                        let chosen = Some(i) == listing.chosen;
                        self.row_area(c, &format!("output.{i}"), Target::SoundOutput(i), row, chosen);
                        let own = if spatil_hud::icons::markup(output.icon).is_some_and(|m| m.contains(Tone::Text.design())) { Tone::Text } else { Tone::Soft };
                        let want = if chosen { Tone::Text } else { Tone::Soft };
                        c.icon_with(&format!("output.{i}.icon"), output.icon, x0 + 28.0, row[1] + 11.0, &[(own, want)]);
                        c.text(&format!("output.{i}.name"), &output.name, x0 + 58.0, row[1] + 11.0, text::NORMAL, if chosen { 500 } else { 400 }, 0.0, Tone::Text.rgba());
                        if chosen {
                            c.icon("output.check", "check", x0 + 336.0, row[1] + 12.0);
                        }
                    }
                }
                Section::Volume => {
                    self.draw_speaker(c, "volume.icon", x0, top, &data);
                    let track = [x0 + 50.0, top + 14.0, 266.0, 6.0];
                    let slider = if data.muted { widgets::slider_off } else { widgets::slider };
                    slider(c, "volume", track, data.volume);
                    self.card.hits.push(Target::Slider(Slider::Volume), [track[0] - 8.0, top, track[2] + 16.0, 34.0]);
                    self.card.hits.round(panels::slider_ring(track), 10.0);
                    let pct = if data.muted { "Muted".to_string() } else { format!("{}%", percent(data.volume)) };
                    let w = c.measure(&pct, text::DETAIL, 400, 0.0);
                    c.text("volume.percent", &pct, x0 + 360.0 - w, top + 9.5, text::DETAIL, 400, 0.0, Tone::Quiet.rgba());
                }
                Section::Spatial => self.draw_spatial(c, x0, top, h),
                Section::Apps => {
                    for (i, (name, volume)) in listing.apps.iter().enumerate() {
                        let y = top + 34.0 * i as f32;
                        c.text(&format!("app.{i}.name"), name, x0 + 20.0, y + 7.5, text::SMALL, 400, 0.0, Tone::Text.rgba());
                        let track = [x0 + 96.0, y + 14.0, 264.0, 4.0];
                        widgets::small_slider(c, &format!("app.{i}"), track, *volume);
                        self.card.hits.push(Target::Slider(Slider::App(i)), [track[0] - 6.0, y, track[2] + 12.0, 32.0]);
                        self.card.hits.round(panels::slider_ring(track), 10.0);
                    }
                }
                Section::Input => {
                    let rect = [x0 + pad::CARD, top, width::PLATE, height::ROW];
                    let ring = over(Tone::White, 0.07, Tone::Card);
                    c.panel("input.row", "outline", PanelInstance::outline(rect, corner::ROW, 1.0, widgets::with_canvas_alpha(c, ring)), Some(ring));
                    c.edge(rect, corner::ROW, Edge::Plain);
                    self.icon_button(c, "input.icon", microphone(data.mic_muted), [x0 + 28.0, top + 12.0], Some(Target::Microphone), [x0 + pad::CARD, top, 40.0, 42.0]);
                    let runs = [
                        Run::text("Input ", 400, Tone::Text.rgba()).id("input.label"),
                        Run::text(format!("· {}", listing.input.as_deref().unwrap_or_default()), 400, Tone::Quiet.rgba()).id("input.detail"),
                    ];
                    c.flow("input.label", &runs, x0 + 58.0, top + 12.5, 268.0, text::ROW, 17.0, Align::Left);
                    if data.mic_muted {
                        let w = c.measure("Off", text::ROW, 400, 0.0);
                        c.text("input.off", "Off", x0 + 352.0 - w, top + 12.5, text::ROW, 400, 0.0, Tone::Text.rgba());
                    }
                }
                Section::Absent => widgets::empty_line(c, "empty", x0 + 58.0, top, "No sound devices"),
                Section::Foot => self.draw_foot(c, x0, top, corner, &data.date, false),
            }
        }
    }

    fn draw_spatial(&mut self, c: &mut Canvas, x0: f32, top: f32, h: f32) {
        widgets::group(c, "spatial.plate", x0, top, h);
        c.text("spatial.title", "Spatial audio", x0 + 28.0, top + 12.0, text::NORMAL, 500, 0.0, Tone::Text.rgba());
        c.text("spatial.detail", "Sound comes from where each window is", x0 + 28.0, top + 30.0, text::DETAIL, 400, 0.0, Tone::Quiet.rgba());
        let on = self.demo.spatial;
        self.switch_at(c, "spatial.switch", "spatial", [x0 + 316.0, top + 18.5, 36.0, 20.0], on, Target::SpatialSwitch);
        // Off fades the diagram to 40%.
        let fade = 0.4 + 0.6 * self.card.switches.value("spatial-fade", on);
        let saved = c.alpha;
        c.alpha *= fade;
        let at = [x0 + 28.0, top + 55.0];
        c.svg("spatial.diagram", diagram_svg(&self.demo.apps), [at[0], at[1], 324.0, 112.0]);
        let (_, base) = spatil_hud::text::css_box(&c.font, text::LABEL, 400);
        for (i, app) in self.demo.apps.clone().iter().enumerate() {
            // SVG `<text x y>` sits on its baseline, 4px right of the dot's edge.
            let x = at[0] + app.dot[0] + app.radius + 4.0;
            let y = at[1] + app.dot[1] + 4.0 - base;
            let color = paint(if app.near { Tone::Text } else { Tone::Quiet });
            c.text(&format!("spatial.label.{i}"), &app.name, x, y, text::LABEL, 400, 0.0, color);
        }
        c.alpha = saved;
    }

    pub fn sound_activate(&mut self, target: Target) {
        match target {
            Target::SoundOutput(i) if self.panel_source(Panel::Sound) == Source::Live => self.ask(Request::SoundOutput(i)),
            Target::SoundOutput(i) => {
                crate::sample::log(&format!("sound output {}", self.demo.outputs.get(i).map_or("", |o| o.name.as_str())));
                self.demo.output = i;
            }
            Target::SpatialSwitch => {
                self.demo.spatial = !self.demo.spatial;
                crate::sample::log(&format!("spatial audio {}", if self.demo.spatial { "on" } else { "off" }));
            }
            Target::Microphone => self.set_mic_muted(!self.control.mic_muted),
            Target::Speaker => self.set_muted(!self.control.muted),
            _ => {}
        }
    }
}

#[cfg(test)]
#[path = "../tests/panels/sound.rs"]
mod tests;
