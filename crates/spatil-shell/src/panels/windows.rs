//! The Windows destination.

use spatil_config::Corner;
use spatil_hud::canvas::{Align, Canvas, Run};
use spatil_hud::css3d::{self, M4};
use spatil_hud::render::panel::PanelInstance;
use spatil_hud::tone::{Edge, Look, Tone, paint};
use spatil_hud::widgets::{self, Style, over};
use spatil_hud::size::{LINE, height, pad, text, width};

use crate::card::Target;
use crate::sample::{DemoWindow, WindowGroup};
use crate::panels::{self, HeadEnd};
use crate::Shell;
use crate::system::Sampled;

const GAP: f32 = 12.0;
/// Further groups are drawn at 62% (`opacity: 0.62`), composited over the card in sRGB.
const FAR: f32 = 0.62;
const LINES: [(f32, Tone); 4] = [(0.64, Tone::ArtLineLit), (0.86, Tone::ArtLine), (0.48, Tone::ArtLine), (0.72, Tone::ArtLine)];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Section {
    Head,
    Front(usize),
    Far(usize),
    Divider(usize),
    Lone,
    Foot,
}

impl Shell {
    fn windows_sections(&self) -> Vec<(Section, f32)> {
        let mut s = vec![(Section::Head, 40.0)];
        for (i, g) in self.demo.groups.iter().enumerate() {
            if i > 0 {
                s.push((Section::Divider(i - 1), 1.0));
            }
            s.push(if g.arrow.is_none() { (Section::Front(i), 134.33) } else { (Section::Far(i), 91.0) });
        }
        if !self.demo.lone.is_empty() {
            if !self.demo.groups.is_empty() {
                s.push((Section::Divider(self.demo.groups.len() - 1), 1.0));
            }
            let n = self.demo.lone.len() as f32;
            s.push((Section::Lone, 19.0 + 2.0 + 40.0 * n + 2.0 * (n - 1.0)));
        }
        s.push((Section::Foot, 56.0));
        s
    }

    pub fn windows_height(&self) -> f32 {
        panels::height(&self.windows_sections().iter().map(|(_, h)| *h).collect::<Vec<_>>(), GAP)
    }

    pub fn draw_windows(&mut self, c: &mut Canvas, card: [f32; 4], corner: Corner) {
        let x0 = card[0];
        let date = self.control_data().date;
        for (section, top, _) in panels::place(corner, card, &self.windows_sections(), Section::Foot, GAP) {
            match section {
                Section::Head => self.panel_head(c, x0, top, "Windows", HeadEnd::Action("Spread out")),
                Section::Front(i) => {
                    let g = self.demo.groups[i].clone();
                    self.draw_front_group(c, i, x0, top, &g);
                }
                Section::Far(i) => {
                    let g = self.demo.groups[i].clone();
                    self.draw_far_group(c, i, x0, top, &g);
                }
                Section::Divider(i) => {
                    c.plate(&format!("divider.{i}"), [x0 + pad::CARD, top, width::PLATE, LINE], 0.0, over(Tone::White, 0.06, Tone::Card));
                }
                Section::Lone => self.draw_lone(c, x0, top),
                Section::Foot => self.draw_foot(c, x0, top, corner, &date, false),
            }
        }
    }

    fn draw_front_group(&mut self, c: &mut Canvas, g_i: usize, x0: f32, top: f32, g: &WindowGroup) {
        let w = c.text(&format!("group.{g_i}.name"), &g.name, x0 + pad::LABEL, top, text::NORMAL, 500, 0.0, Tone::Text.rgba());
        c.text(&format!("group.{g_i}.where"), &g.where_, x0 + pad::LABEL + w + 8.0, top + 2.0, text::DETAIL, 400, 0.0, Tone::Quiet.rgba());
        let col = (width::PLATE - 20.0) / 3.0;
        let thumb_h = col * 10.0 / 16.0;
        for (i, win) in g.windows.iter().enumerate().take(3) {
            let x = x0 + pad::CARD + (col + 10.0) * i as f32;
            let y = top + 28.0;
            self.draw_thumb(c, i, x, y, col, thumb_h, win);
            c.text(&format!("win.{i}.name"), &win.app, x + 2.0, y + thumb_h + 6.0, text::SMALL, 500, 0.0, Tone::Text.rgba());
            c.text(&format!("win.{i}.detail"), &win.title, x + 2.0, y + thumb_h + 23.0, text::LABEL, 400, 0.0, Tone::Quiet.rgba());
            self.hit_area(c, &format!("win.{i}"), Target::WindowThumb(g_i, i), [x, y, col, 106.33]);
        }
    }

    /// One thumbnail turned `rotateY(yaw)` about its centre (no perspective reaches it).
    #[allow(clippy::too_many_arguments)]
    fn draw_thumb(&mut self, c: &mut Canvas, i: usize, x: f32, y: f32, w: f32, h: f32, win: &DemoWindow) {
        let m = css3d::element([x as f64, y as f64], M4::rotate_y(win.yaw as f64), [w as f64 / 2.0, h as f64 / 2.0]);
        let mut shadow = Tone::Black.rgba();
        shadow[3] = 0.45;
        self.projected(c, &format!("win.{i}.shadow"), &m, w, h, |r| PanelInstance::shadow(r, 8.0, 0.0, 8.0, 18.0, shadow), None);
        let ring = over(Tone::White, 0.06, Tone::Card);
        let (wide, ring) = if Look::worn().more { (Edge::Plain.width(), Tone::Edge.rgba()) } else { (1.0, ring) };
        self.projected(c, &format!("win.{i}.ring"), &m, w, h, |r| PanelInstance::ring(r, 8.0, wide, ring), None);
        self.projected(c, &format!("win.{i}.thumb"), &m, w, h, |r| PanelInstance::fill(r, 8.0, Tone::ArtGlass.rgba()), Some(Tone::ArtGlass.rgba()));
        // The title bar is clipped by the plate's rounded corners: a rounded bar whose lower
        // half is covered again in the plate's colour.
        self.projected(c, &format!("win.{i}.bar"), &m, w, 18.0, |r| PanelInstance::fill(r, 8.0, Tone::ArtBar.rgba()), Some(Tone::ArtBar.rgba()));
        self.projected(c, &format!("win.{i}.bar.cut"), &m, w, h, |_| PanelInstance::fill([0.0, 10.0, w, 8.0], 0.0, Tone::ArtGlass.rgba()), None);
        c.log_as(&format!("win.{i}.bar"), css3d::bounds(&m.corners(w as f64, 10.0)));
        let inner = w - 16.0;
        for (j, (frac, color)) in LINES.iter().enumerate() {
            let r = [8.0, 17.0 + 8.0 * j as f32, inner * frac, 3.0];
            let lm = m.mul(&M4::translate(r[0] as f64, r[1] as f64, 0.0));
            self.projected(c, &format!("win.{i}.line.{j}"), &lm, r[2], 3.0, |rr| PanelInstance::fill(rr, 2.0, paint(*color)), Some(paint(*color)));
        }
        if win.focused {
            let (wide, ink) = if Look::worn().more { (Edge::Chosen.width(), Edge::Chosen.tone().rgba()) } else { (2.0, Tone::AccentLine.rgba()) };
            self.projected(c, &format!("win.{i}.focus"), &m, w, h, |r| PanelInstance::outline(r, 8.0, wide, ink), Some(ink));
        }
    }

    fn draw_far_group(&mut self, c: &mut Canvas, g_i: usize, x0: f32, top: f32, g: &WindowGroup) {
        let w = c.text(&format!("group.{g_i}.name"), &g.name, x0 + pad::LABEL, top + 5.0, text::NORMAL, 500, 0.0, Tone::Text.rgba());
        let ax = x0 + pad::LABEL + w + 8.0;
        if let Some(arrow) = g.arrow {
            c.icon(&format!("group.{g_i}.arrow"), arrow, ax, top + 8.0);
        }
        c.text(&format!("group.{g_i}.where"), &g.where_, ax + 16.0, top + 6.5, text::DETAIL, 400, 0.0, Tone::Quiet.rgba());
        let bw = c.measure("Bring here", text::SMALL, 500, 0.0) + 20.0;
        let bring = [x0 + 362.0 - bw, top, bw, height::WORDS];
        let hover = self.hovering(&Target::BringHere(g_i));
        widgets::button(c, &format!("group.{g_i}.bring"), bring, 8.0, Style::Icon(Some(Tone::Plate)), "Bring here", text::SMALL, 500, hover);
        self.card.hits.push(Target::BringHere(g_i), bring);
        self.card.hits.round(bring, 8.0);
        let y = top + 36.0;
        let card = Tone::Card.rgba();
        c.group = (!Look::worn().more).then_some((FAR, card));
        for (j, _) in g.windows.iter().enumerate().take(2) {
            let r = [x0 + pad::LABEL + 98.0 * j as f32, y, 88.0, 55.0];
            let (wide, ring) = if Look::worn().more { (Edge::Plain.width(), Tone::Edge.rgba()) } else { (1.0, over(Tone::White, 0.05, Tone::Card)) };
            let ring = c.ink(ring);
            c.panel(&format!("group.{g_i}.thumb.{j}.ring"), "ring", PanelInstance::ring(r, 7.0, wide, ring), None);
            c.plate(&format!("group.{g_i}.thumb.{j}"), r, 7.0, Tone::ArtGlass);
            c.plate(&format!("group.{g_i}.thumb.{j}.bar"), [r[0], r[1], 88.0, 15.0], 7.0, Tone::ArtBar);
            c.plate(&format!("group.{g_i}.thumb.{j}.cut"), [r[0], r[1] + 8.0, 88.0, 7.0], 0.0, Tone::ArtGlass);
            c.log_as(&format!("group.{g_i}.thumb.{j}.bar"), [r[0], r[1], 88.0, 8.0]);
            self.card.hits.push(Target::WindowThumb(g_i, j), r);
            self.card.hits.round(r, 8.0);
        }
        let lh = 16.1;
        c.paragraph(&format!("group.{g_i}.apps"), &g.apps, x0 + 214.0, y + (55.0 - lh) * 0.5, 150.0, text::DETAIL, 400, lh, Tone::Quiet.rgba(), Align::Left);
        c.group = None;
    }

    fn draw_lone(&mut self, c: &mut Canvas, x0: f32, top: f32) {
        widgets::section_label(c, "lone", x0 + pad::LABEL, top, x0 + 362.0, "On their own", false, None);
        // Away from the row's edge, where it has one.
        let inset = if Look::worn().more { 12.0 } else { 0.0 };
        for (i, lone) in self.demo.lone.clone().iter().enumerate() {
            let y = top + 21.0 + 42.0 * i as f32;
            let row = [x0 + pad::CARD, y, width::PLATE, 40.0];
            self.row_area(c, &format!("lone.{i}"), Target::LoneWindow(i), row, false);
            let runs = [
                Run::text(format!("{} ", lone.app), 400, Tone::Text.rgba()).id(format!("lone.{i}.name")),
                Run::text(format!("· {}", lone.title), 400, Tone::Quiet.rgba()).id(format!("lone.{i}.detail")),
            ];
            c.flow(&format!("lone.{i}.name"), &runs, x0 + pad::LABEL + inset, y + 11.5, 280.0 - 2.0 * inset, text::ROW, 17.0, Align::Left);
            c.icon(&format!("lone.{i}.arrow"), lone.arrow, x0 + width::PLATE - inset, y + 13.0);
            let w = c.measure(&lone.direction, text::DETAIL, 400, 0.0);
            c.text(&format!("lone.{i}.direction"), &lone.direction, x0 + 336.0 - inset - w, y + 12.5, text::DETAIL, 400, 0.0, Tone::Quiet.rgba());
        }
    }

    pub fn windows_activate(&mut self, target: Target) {
        match target {
            Target::HeadAction => self.sampled("spread out", Sampled::SpreadOut),
            Target::BringHere(g) => {
                if let Some(group) = self.demo.groups.get(g) {
                    self.sampled(&format!("bring {} here", group.name), Sampled::Group(g));
                }
            }
            Target::WindowThumb(g, i) => {
                if let Some(w) = self.demo.groups.get(g).and_then(|g| g.windows.get(i)) {
                    self.sampled(&format!("fly to {} ({})", w.app, w.title), Sampled::Window(g, i));
                }
            }
            Target::LoneWindow(i) => {
                if let Some(w) = self.demo.lone.get(i) {
                    self.sampled(&format!("fly to {} ({})", w.app, w.title), Sampled::Lone(i));
                }
            }
            _ => {}
        }
    }
}
