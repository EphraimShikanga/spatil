//! The Sound selector, laid out from `Sound.spec.json`.

use crate::renderer::orb::Corner;
use crate::hud::render::panel::PanelInstance;
use crate::hud::canvas::{Align, Canvas, Run};
use crate::familiar::card::{Slider, Target};
use crate::familiar::card::Panel;
use crate::familiar::sample::{SoundApp, SoundOutput, Source};
use crate::familiar::panels::{self, HeadEnd};
use crate::hud::widgets::{self, hex, over};
use crate::state::SpatilState;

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

/// What the selector lists, from PipeWire or the demo.
struct Listing {
    outputs: Vec<SoundOutput>,
    chosen: Option<usize>,
    apps: Vec<(String, f32)>,
    input: Option<String>,
}

/// The top-down diagram's shapes in its own 324x112 box, drawn over the spatial plate.
/// Labels are HUD text; see `draw_sound`.
pub fn diagram_svg(apps: &[SoundApp]) -> String {
    let mut s = String::from(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="324" height="112" viewBox="0 0 324 112"><rect width="324" height="112" fill="#1D2128"/><path d="M122 104a40 40 0 0 1 80 0M87 104a75 75 0 0 1 150 0M52 104a110 110 0 0 1 220 0" fill="none" stroke="rgba(255,255,255,0.08)" stroke-width="1"/><line x1="162" y1="104" x2="162" y2="0" stroke="rgba(255,255,255,0.05)"/><circle cx="162" cy="104" r="6" fill="#2B3037" stroke="#9AA3AF" stroke-width="1.2"/><path d="M159 99.5h6" stroke="#9AA3AF" stroke-width="1.2" stroke-linecap="round"/>"##,
    );
    for app in apps {
        let fill = if app.near { "#F2F4F8" } else { "#7E8693" };
        s.push_str(&format!(r#"<circle cx="{}" cy="{}" r="{}" fill="{fill}"/>"#, app.dot[0], app.dot[1], app.radius));
    }
    s.push_str("</svg>");
    s
}

impl SpatilState {
    fn sound_listing(&self) -> Listing {
        match (self.panel_source(Panel::Sound), self.sound.as_ref()) {
            (Source::Live, Some(sound)) => Listing {
                outputs: sound
                    .sinks
                    .iter()
                    .map(|s| SoundOutput { name: crate::services::sanitize::sanitize(&s.name), icon: s.icon.design_icon() })
                    .collect(),
                chosen: sound.default_sink,
                apps: sound.apps.iter().map(|a| (crate::services::sanitize::sanitize(&a.name), a.volume)).collect(),
                input: sound.input().map(|i| crate::services::sanitize::sanitize(&i.name)),
            },
            _ => Listing {
                outputs: self.demo.outputs.clone(),
                chosen: Some(self.demo.output),
                apps: self.demo.apps.iter().map(|a| (a.name.clone(), a.volume)).collect(),
                input: Some(self.demo.input.clone()),
            },
        }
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
                    c.plate("outputs.group", [x0 + 16.0, top, 348.0, h], 14.0, hex("#1D2128"));
                    let rows = widgets::radio_rows([x0 + 16.0, top, 348.0, h], 4.0, 40.0, listing.outputs.len());
                    for (i, row) in rows.into_iter().enumerate() {
                        let output = &listing.outputs[i];
                        let chosen = Some(i) == listing.chosen;
                        self.hit_area(c, &format!("output.{i}"), Target::SoundOutput(i), row);
                        let own = if crate::hud::icons::markup(output.icon).is_some_and(|m| m.contains("#F2F4F8")) { "#F2F4F8" } else { "#C9CFD8" };
                        let want = if chosen { "#F2F4F8" } else { "#C9CFD8" };
                        c.icon_with(&format!("output.{i}.icon"), output.icon, x0 + 28.0, row[1] + 11.0, &[(own, want)]);
                        c.text(&format!("output.{i}.name"), &output.name, x0 + 58.0, row[1] + 11.0, 13.0, if chosen { 500 } else { 400 }, 0.0, hex("#F2F4F8"));
                        if chosen {
                            c.icon("output.check", "check", x0 + 336.0, row[1] + 12.0);
                        }
                    }
                }
                Section::Volume => {
                    c.icon("volume.icon", "volume", x0 + 20.0, top + 8.0);
                    let track = [x0 + 50.0, top + 14.0, 266.0, 6.0];
                    widgets::slider(c, "volume", track, data.volume);
                    self.card.hits.push(Target::Slider(Slider::Volume), [track[0] - 8.0, top, track[2] + 16.0, 34.0]);
                    let pct = format!("{}%", (data.volume * 100.0).round() as i32);
                    let w = c.measure(&pct, 11.5, 400, 0.0);
                    c.text("volume.percent", &pct, x0 + 360.0 - w, top + 9.5, 11.5, 400, 0.0, hex("#9AA3AF"));
                }
                Section::Spatial => self.draw_spatial(c, x0, top, h),
                Section::Apps => {
                    for (i, (name, volume)) in listing.apps.iter().enumerate() {
                        let y = top + 34.0 * i as f32;
                        c.text(&format!("app.{i}.name"), name, x0 + 20.0, y + 7.5, 12.0, 400, 0.0, hex("#F2F4F8"));
                        let track = [x0 + 96.0, y + 14.0, 264.0, 4.0];
                        widgets::small_slider(c, &format!("app.{i}"), track, *volume);
                        self.card.hits.push(Target::Slider(Slider::App(i)), [track[0] - 6.0, y, track[2] + 12.0, 32.0]);
                    }
                }
                Section::Input => {
                    let rect = [x0 + 16.0, top, 348.0, 42.0];
                    let hover = self.hovering(&Target::SoundInput);
                    if hover {
                        c.plate("input.hover", rect, 12.0, hex("#1D2128"));
                    }
                    let ring = over("#FFFFFF", 0.07, "#171B22");
                    c.panel("input.row", "outline", PanelInstance::outline(rect, 12.0, 1.0, widgets::with_canvas_alpha(c, ring)), Some(ring));
                    self.card.hits.push(Target::SoundInput, rect);
                    c.icon("input.icon", "mic", x0 + 28.0, top + 12.0);
                    let runs = [
                        Run::text("Input ", 400, hex("#F2F4F8")).id("input.label"),
                        Run::text(format!("· {}", listing.input.as_deref().unwrap_or_default()), 400, hex("#9AA3AF")).id("input.detail"),
                    ];
                    c.flow("input.label", &runs, x0 + 58.0, top + 12.5, 268.0, 12.5, 17.0, Align::Left);
                    c.icon("input.chevron", "chevron", x0 + 338.0, top + 14.0);
                }
                Section::Absent => widgets::empty_line(c, "empty", x0 + 58.0, top, "No sound devices"),
                Section::Foot => self.draw_foot(c, x0, top, corner, &data.date, false),
            }
        }
    }

    fn draw_spatial(&mut self, c: &mut Canvas, x0: f32, top: f32, h: f32) {
        c.plate("spatial.plate", [x0 + 16.0, top, 348.0, h], 14.0, hex("#1D2128"));
        c.text("spatial.title", "Spatial audio", x0 + 28.0, top + 12.0, 13.0, 500, 0.0, hex("#F2F4F8"));
        c.text("spatial.detail", "Sound comes from where each window is", x0 + 28.0, top + 30.0, 11.5, 400, 0.0, hex("#9AA3AF"));
        let on = self.demo.spatial;
        self.switch_at(c, "spatial.switch", "spatial", [x0 + 316.0, top + 18.5, 36.0, 20.0], on, Target::SpatialSwitch);
        // Off fades the diagram to 40%.
        let fade = 0.4 + 0.6 * self.card.switches.value("spatial-fade", on);
        let saved = c.alpha;
        c.alpha *= fade;
        let at = [x0 + 28.0, top + 55.0];
        c.svg("spatial.diagram", diagram_svg(&self.demo.apps), [at[0], at[1], 324.0, 112.0]);
        let (_, base) = crate::hud::text::css_box(&c.font, 11.0, 400);
        for (i, app) in self.demo.apps.clone().iter().enumerate() {
            // SVG `<text x y>` sits on its baseline, 4px right of the dot's edge.
            let x = at[0] + app.dot[0] + app.radius + 4.0;
            let y = at[1] + app.dot[1] + 4.0 - base;
            let color = hex(if app.near { "#F2F4F8" } else { "#9AA3AF" });
            c.text(&format!("spatial.label.{i}"), &app.name, x, y, 11.0, 400, 0.0, color);
        }
        c.alpha = saved;
    }

    pub fn sound_activate(&mut self, target: Target) {
        match target {
            Target::SoundOutput(i) if self.panel_source(Panel::Sound) == Source::Live => {
                let Some(sound) = self.sound.as_mut() else {
                    return;
                };
                let Some(id) = sound.sinks.get(i).map(|s| s.id) else {
                    return;
                };
                sound.default_sink = Some(i);
                self.refresh_sound();
                self.sound_request(crate::services::pipewire::Request::SetDefault(id));
            }
            Target::SoundOutput(i) => {
                crate::familiar::sample::log(&format!("sound output {}", self.demo.outputs.get(i).map_or("", |o| o.name.as_str())));
                self.demo.output = i;
            }
            Target::SpatialSwitch => {
                self.demo.spatial = !self.demo.spatial;
                crate::familiar::sample::log(&format!("spatial audio {}", if self.demo.spatial { "on" } else { "off" }));
            }
            Target::SoundInput => self.card_note("Input"),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_diagram_is_the_designs_svg_with_the_demo_dots() {
        let svg = diagram_svg(&crate::familiar::sample::Demo::design().apps);
        assert!(svg.contains(r##"<circle cx="112" cy="66" r="6" fill="#F2F4F8"/>"##));
        assert!(svg.contains(r##"<circle cx="238" cy="26" r="4" fill="#7E8693"/>"##));
        assert!(resvg::usvg::Tree::from_str(&svg, &resvg::usvg::Options::default()).is_ok());
    }
}
