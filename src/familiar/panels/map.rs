//! The Map destination: a small projected model of the world, laid out from `Map.spec.json`.

use crate::renderer::orb::Corner;
use crate::hud::render::panel::PanelInstance;
use crate::hud::canvas::{Align, Canvas, Run};
use crate::familiar::card::Target;
use crate::hud::css3d::{self, M4};
use crate::familiar::panels::{self, HeadEnd};
use crate::hud::widgets::{self, hex, mix, over};
use crate::state::SpatilState;

const GAP: f32 = 12.0;
const WELL: [f32; 2] = [348.0, 270.0];
/// Map.dc.html's labels, at their design positions in the well, and their colours.
const LABELS: [(&str, [f32; 2], &str); 4] = [
    ("Workbench", [150.0, 22.0], "#F2F4F8"),
    ("Reading", [236.0, 214.0], "#9AA3AF"),
    ("Music", [22.0, 150.0], "#9AA3AF"),
    ("Mail", [266.0, 78.0], "#9AA3AF"),
];
const LABEL_IDS: [&str; 4] = ["workbench", "reading", "music", "mail"];
const ZOOM_STEP: f32 = 1.15;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Section {
    Head,
    Well,
    Hint,
    Views,
    Readout,
    Foot,
}

/// The pose the user turned and zoomed the model to.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MapPose {
    pub yaw: f32,
    pub zoom: f32,
}

impl Default for MapPose {
    fn default() -> Self {
        Self { yaw: 0.0, zoom: 1.0 }
    }
}

/// The floor's plane: the well's `perspective: 760px` at 50% 20%, then the floor's
/// `translateY(-18px) rotateX(60deg) rotateZ(-24deg)` about its centre, plus the pose.
pub fn floor(well: [f32; 2], pose: MapPose) -> M4 {
    let t = M4::translate(0.0, -18.0, 0.0)
        .mul(&M4::rotate_x(60.0))
        .mul(&M4::rotate_z(-24.0 + pose.yaw as f64))
        .mul(&M4::scale(pose.zoom as f64));
    M4::translate(well[0] as f64, well[1] as f64, 0.0)
        .mul(&css3d::perspective(760.0, [WELL[0] as f64 * 0.5, WELL[1] as f64 * 0.2]))
        .mul(&css3d::element([24.0, 0.0], t, [150.0, 150.0]))
}

/// A standing window: its 0x0 foot at `at`, turned, then the span stood up on its bottom edge.
pub fn standing(floor: &M4, at: [f32; 2], turn: f32, size: [f32; 2]) -> M4 {
    floor
        .mul(&css3d::element([at[0] as f64, at[1] as f64], M4::rotate_z(turn as f64), [0.0, 0.0]))
        .mul(&css3d::element([0.0, -size[1] as f64], M4::rotate_x(-90.0), [size[0] as f64 * 0.5, size[1] as f64]))
}

/// The floor point under a screen point (inverting the floor's homography).
pub fn unproject(m: &M4, p: [f32; 2]) -> [f64; 2] {
    let h = m.plane();
    let h: [[f64; 3]; 3] = h.map(|r| r.map(|v| v as f64));
    let det = h[0][0] * (h[1][1] * h[2][2] - h[1][2] * h[2][1]) - h[0][1] * (h[1][0] * h[2][2] - h[1][2] * h[2][0])
        + h[0][2] * (h[1][0] * h[2][1] - h[1][1] * h[2][0]);
    let inv = [
        [(h[1][1] * h[2][2] - h[1][2] * h[2][1]) / det, (h[0][2] * h[2][1] - h[0][1] * h[2][2]) / det, (h[0][1] * h[1][2] - h[0][2] * h[1][1]) / det],
        [(h[1][2] * h[2][0] - h[1][0] * h[2][2]) / det, (h[0][0] * h[2][2] - h[0][2] * h[2][0]) / det, (h[0][2] * h[1][0] - h[0][0] * h[1][2]) / det],
        [(h[1][0] * h[2][1] - h[1][1] * h[2][0]) / det, (h[0][1] * h[2][0] - h[0][0] * h[2][1]) / det, (h[0][0] * h[1][1] - h[0][1] * h[1][0]) / det],
    ];
    let (x, y) = (p[0] as f64, p[1] as f64);
    let w = inv[2][0] * x + inv[2][1] * y + inv[2][2];
    [(inv[0][0] * x + inv[0][1] * y + inv[0][2]) / w, (inv[1][0] * x + inv[1][1] * y + inv[1][2]) / w]
}

fn in_quad(c: &[[f32; 2]; 4], p: [f32; 2]) -> bool {
    let mut sign = 0.0f32;
    for i in 0..4 {
        let (a, b) = (c[i], c[(i + 1) % 4]);
        let cross = (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0]);
        if cross.abs() < 1e-6 {
            continue;
        }
        if sign == 0.0 {
            sign = cross.signum();
        } else if cross.signum() != sign {
            return false;
        }
    }
    true
}

impl SpatilState {
    fn map_sections(&self) -> Vec<(Section, f32)> {
        vec![
            (Section::Head, 40.0),
            (Section::Well, WELL[1]),
            (Section::Hint, 15.0),
            (Section::Views, 30.0),
            (Section::Readout, 24.0),
            (Section::Foot, 56.0),
        ]
    }

    pub fn map_height(&self) -> f32 {
        panels::height(&self.map_sections().iter().map(|(_, h)| *h).collect::<Vec<_>>(), GAP)
    }

    pub fn draw_map(&mut self, c: &mut Canvas, card: [f32; 4], corner: Corner) {
        let x0 = card[0];
        let date = self.control_data().date;
        for (section, top, _) in panels::place(corner, card, &self.map_sections(), Section::Foot, GAP) {
            match section {
                Section::Head => {
                    let world = self.world_label();
                    self.panel_head(c, x0, top, "Map", HeadEnd::Label(world));
                }
                Section::Well => self.draw_model(c, [x0 + 16.0, top]),
                Section::Hint => {
                    c.text("hint", "Click to fly there. Drag to turn the model.", x0 + 18.0, top, 11.5, 400, 0.0, hex("#9AA3AF"));
                }
                Section::Views => {
                    let mut x = x0 + 16.0;
                    for (i, v) in self.demo.views.clone().iter().enumerate() {
                        let w = widgets::chip_width(c, &v.name);
                        let r = [x, top, w, 30.0];
                        let hover = self.hovering(&Target::MapView(i));
                        widgets::pill(c, &format!("view.{i}"), r, &v.name, i == self.demo.view, hover);
                        self.card.hits.push(Target::MapView(i), r);
                        x += w + 6.0;
                    }
                    let w = widgets::chip_width(c, "Save this view");
                    let r = [x, top, w, 30.0];
                    let hover = self.hovering(&Target::MapSave);
                    widgets::outline_pill(c, "save", r, "Save this view", hover);
                    self.card.hits.push(Target::MapSave, r);
                }
                Section::Readout => {
                    c.plate("readout.rule", [x0 + 16.0, top, 348.0, 1.0], 0.0, over("#FFFFFF", 0.06, "#171B22"));
                    let mut x = x0 + 18.0;
                    for (i, (k, v)) in self.demo.readout.clone().iter().enumerate() {
                        let runs = [
                            Run::text(format!("{k} "), 400, hex("#9AA3AF")).id(format!("readout.{i}.key")),
                            Run::text(v.clone(), 400, hex("#F2F4F8")).id(format!("readout.{i}.value")),
                        ];
                        c.flow(&format!("readout.{i}.key"), &runs, x, top + 9.0, 300.0, 11.5, 15.0, Align::Left);
                        x += c.measure(&format!("{k} "), 11.5, 400, 0.0) + c.measure(v, 11.5, 400, 0.0) + 16.0;
                    }
                }
                Section::Foot => self.draw_foot(c, x0, top, corner, &date, false),
            }
        }
    }

    fn draw_model(&mut self, c: &mut Canvas, at: [f32; 2]) {
        let well = [at[0], at[1], WELL[0], WELL[1]];
        let bg = "#0C0E11";
        c.plate("well", well, 14.0, hex(bg));
        let ring = over("#FFFFFF", 0.05, bg);
        c.panel("well.ring", "outline", PanelInstance::outline(well, 14.0, 1.0, widgets::with_canvas_alpha(c, ring)), Some(ring));
        self.card.hits.push(Target::MapWell, well);
        let pose = self.card.map_pose;
        let m = floor(at, pose);
        let clip = |p: PanelInstance| p.clipped(well, 14.0);
        let mut line = hex("#FFFFFF");
        line[3] = 0.08;
        self.projected(c, "model.floor", &m, 300.0, 300.0, |r| clip(PanelInstance::grid(r, 6.0, 30.0, 1.0, line).over(hex(bg))), None);
        // The "you" group sits at (150, 168) on the floor.
        let you = m.mul(&M4::translate(150.0, 168.0, 0.0));
        let mut cone = hex("#4A90E2");
        cone[3] = 0.10;
        let cone_m = you.mul(&M4::translate(-70.0, -110.0, 0.0));
        self.projected(c, "model.cone", &cone_m, 140.0, 110.0, |r| clip(PanelInstance::triangle(r, cone).over(hex(bg))), None);
        let dot_m = you.mul(&M4::translate(-7.0, -7.0, 0.0));
        let mut halo = hex("#4A90E2");
        halo[3] = 0.22;
        let under = over("#4A90E2", 0.10, bg);
        self.projected(c, "model.you.ring", &dot_m, 14.0, 14.0, |r| clip(PanelInstance::ring(r, 7.0, 4.0, halo).over(under)), None);
        self.projected(c, "model.you", &dot_m, 14.0, 14.0, |r| clip(PanelInstance::fill(r, 7.0, hex("#4A90E2"))), Some(hex("#4A90E2")));

        // Painter's order: the farthest window (largest w at its centre) first.
        let windows = self.demo.map_windows.clone();
        let mut order: Vec<(usize, f64)> = windows
            .iter()
            .enumerate()
            .map(|(i, w)| {
                let s = standing(&m, w.at, w.turn, w.size);
                let (cx, cy) = (w.size[0] as f64 * 0.5, w.size[1] as f64 * 0.5);
                (i, s.0[3][0] * cx + s.0[3][1] * cy + s.0[3][3])
            })
            .collect();
        order.sort_by(|a, b| b.1.total_cmp(&a.1));
        self.card.map_quads.clear();
        for (i, _) in order {
            let w = &windows[i];
            let s = standing(&m, w.at, w.turn, w.size);
            let color = hex(w.color);
            self.projected(c, &format!("model.window.{i}"), &s, w.size[0], w.size[1], |r| clip(PanelInstance::fill(r, 2.0, color)), Some(color));
            if w.focused {
                self.projected(c, &format!("model.window.{i}.focus"), &s, w.size[0], w.size[1], |r| clip(PanelInstance::outline(r, 2.0, 2.0, hex("#4A90E2"))), None);
            }
            self.card.map_quads.push((i, s.corners(w.size[0] as f64, w.size[1] as f64)));
        }

        // Labels ride on the floor: anchored where the design puts them at the first pose.
        let first = floor(at, MapPose::default());
        c.begin_clip(well);
        for (i, (name, pos, color)) in LABELS.iter().enumerate() {
            let anchor = unproject(&first, [at[0] + pos[0], at[1] + pos[1]]);
            let p = m.project(anchor[0], anchor[1]);
            c.text(&format!("model.label.{}", LABEL_IDS[i]), name, p[0] as f32, p[1] as f32, 11.0, 400, 0.0, hex(color));
        }
        c.end_clip();

        // Zoom out, zoom in, centre: 30px buttons, 6 apart, 10 from the well's corner.
        let button_bg = mix(hex(bg), hex("#1D2128"), 0.9);
        for (i, (icon, size, target)) in
            [("zoom-out", 14.0, Target::MapZoomOut), ("zoom-in", 14.0, Target::MapZoomIn), ("centre", 15.0, Target::MapCentre)]
                .into_iter()
                .enumerate()
        {
            let r = [at[0] + 236.0 + 36.0 * i as f32, at[1] + 230.0, 30.0, 30.0];
            let hover = self.hovering(&target);
            c.plate(&format!("model.button.{i}"), r, 9.0, if hover { hex("#23272E") } else { button_bg });
            c.icon(&format!("model.button.{i}.icon"), icon, r[0] + (30.0 - size) * 0.5, r[1] + (30.0 - size) * 0.5);
            self.card.hits.push(target, r);
        }
    }

    /// A press in the well starts a turn; releasing without moving is a click (fly there).
    pub fn map_press(&mut self, point: smithay::utils::Point<f64, smithay::utils::Logical>) {
        self.card.map_drag = Some((point.x, self.card.map_pose.yaw, false));
    }

    pub fn map_motion(&mut self, x: f64) {
        if let Some((start, yaw, moved)) = self.card.map_drag.as_mut() {
            let dx = (x - *start) as f32;
            if dx.abs() > 3.0 {
                *moved = true;
            }
            if *moved {
                self.card.map_pose.yaw = *yaw + dx * 0.5;
            }
        }
    }

    pub fn map_release(&mut self, point: smithay::utils::Point<f64, smithay::utils::Logical>) {
        if let Some((_, _, moved)) = self.card.map_drag.take()
            && !moved
        {
            let p = [point.x as f32, point.y as f32];
            let hit = self.card.map_quads.iter().rev().find(|(_, q)| in_quad(q, p)).map(|(i, _)| *i);
            if let Some(w) = hit.and_then(|i| self.demo.map_windows.get(i)) {
                crate::familiar::sample::log(&format!("fly to {}", w.group));
            }
        }
    }

    pub fn map_activate(&mut self, target: Target) {
        match target {
            Target::MapZoomIn => self.card.map_pose.zoom = (self.card.map_pose.zoom * ZOOM_STEP).min(1.8),
            Target::MapZoomOut => self.card.map_pose.zoom = (self.card.map_pose.zoom / ZOOM_STEP).max(0.55),
            Target::MapCentre => self.card.map_pose = MapPose::default(),
            Target::MapView(i) => {
                if let Some(v) = self.demo.views.get(i) {
                    crate::familiar::sample::log(&format!("fly to saved view {}", v.name));
                    self.demo.view = i;
                }
            }
            Target::MapSave => crate::familiar::sample::log("save this view"),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: [f32; 4], b: [f32; 4], tol: f32) -> bool {
        a.iter().zip(b).all(|(x, y)| (x - y).abs() < tol)
    }

    #[test]
    fn the_first_pose_is_the_designs() {
        // Map.spec.json, card-relative: the well at (16, 64).
        let m = floor([16.0, 64.0], MapPose::default());
        let f = css3d::bounds(&m.corners(300.0, 300.0));
        assert!(near(f, [7.75, 100.85, 399.08, 245.76], 0.1), "floor {f:?}");
        let s = standing(&m, [156.0, 52.0], 0.0, [48.0, 32.0]);
        let w = css3d::bounds(&s.corners(48.0, 32.0));
        assert!(near(w, [158.28, 113.06, 40.29, 33.91], 0.1), "a Workbench window {w:?}");
        let s = standing(&m, [262.0, 110.0], 70.0, [38.0, 26.0]);
        let w = css3d::bounds(&s.corners(38.0, 26.0));
        assert!(near(w, [268.69, 131.41, 28.89, 34.24], 0.1), "Mail {w:?}");
    }

    #[test]
    fn labels_unproject_onto_the_floor_and_back() {
        let m = floor([16.0, 64.0], MapPose::default());
        let a = unproject(&m, [166.0, 86.0]);
        let p = m.project(a[0], a[1]);
        assert!((p[0] - 166.0).abs() < 1e-3 && (p[1] - 86.0).abs() < 1e-3, "{p:?}");
    }

    #[test]
    fn turning_moves_the_model() {
        let a = floor([16.0, 64.0], MapPose::default());
        let b = floor([16.0, 64.0], MapPose { yaw: 30.0, zoom: 1.0 });
        assert_ne!(a.corners(300.0, 300.0), b.corners(300.0, 300.0));
    }
}
