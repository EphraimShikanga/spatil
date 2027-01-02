//! The Displays panel: the arrangement as tilted slabs, the chosen screen's settings, the model.

use spatil_config::{Corner, OutputModel};
use spatil_hud::canvas::Canvas;
use spatil_hud::css3d::{self, M4};
use spatil_hud::render::panel::PanelInstance;
use spatil_hud::tone::{Edge, Look, Tone, paint};
use spatil_hud::widgets::self;
use spatil_hud::size::{corner, pad, text, width};

use crate::Shell;
use crate::card::{Panel, Slider, Target};
use crate::keys::PanelKey;
use crate::panels::{self, HeadEnd};
use crate::sample::Source;
use crate::system::{DisplayRequest, Displays, Request, Screen};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Section {
    Head,
    Arrangement,
    Screen,
    Model,
    Foot,
}

pub const SCALES: [f64; 4] = [1.0, 1.25, 1.5, 2.0];
const MODELS: [(OutputModel, &str, &str, &str); 3] = [
    (OutputModel::Continuous, "One world", "world-one", "Each screen carries on where the one beside it ends."),
    (OutputModel::Independent, "Each its own", "world-each", "Each screen looks around the world on its own."),
    (OutputModel::Mirror, "Mirror", "world-mirror", "Every screen shows the same view."),
];
/// The slabs' box: `perspective: 520px` over a 348x64 strip, the group tilted 26° about its centre.
const STRIP: [f32; 2] = [width::PLATE, 64.0];
const GROUP_H: f32 = 56.0;
const TILT: f64 = 26.0;
const GAP: f32 = 4.0;
/// Width a column of slabs may take, so two screens fill the design's 184.
const COLUMN_W: f32 = 90.0;
const DRAG_START: f64 = 3.0;

/// A press on a slab or on the orb's dot, until release.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum DisplayDrag {
    Slab { index: usize, from: [f64; 2], to: [f64; 2], moved: bool },
    Dot { from: [f64; 2], to: [f64; 2] },
}

/// What the keys have picked up, and where it would be put down.
#[derive(Debug, Clone, PartialEq)]
pub enum Held {
    Slab { name: String, place: [i32; 2] },
    /// The orb, over the screen of this name.
    Dot { over: String },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
    Up,
    Down,
}

impl Side {
    pub const ALL: [Self; 4] = [Self::Left, Self::Right, Self::Up, Self::Down];

    /// How far `to` lies on this side of `from`, and how far off the straight way.
    fn of(self, from: [i32; 2], to: [i32; 2]) -> (i32, i32) {
        let (dx, dy) = (to[0] - from[0], to[1] - from[1]);
        match self {
            Self::Left => (-dx, dy.abs()),
            Self::Right => (dx, dy.abs()),
            Self::Up => (-dy, dx.abs()),
            Self::Down => (dy, dx.abs()),
        }
    }
}

/// What the keys do while something is picked up, in place of the line about the model.
const HELD: &str = "Arrows move it. Enter puts it down, Escape leaves it.";

#[derive(Debug, Default)]
pub struct DisplaysUi {
    pub(crate) held: Option<Held>,
    /// The chosen screen by name, once the user has picked one.
    pub selected: Option<String>,
    pub drag: Option<DisplayDrag>,
    /// Where each slab was drawn (screen px), for drops.
    pub slabs: Vec<[f32; 4]>,
}

/// The slabs in the group's own px: (rects in screen order, the group's width, px per layout px).
pub fn slab_layout(screens: &[Screen]) -> (Vec<[f32; 4]>, f32, f64) {
    if screens.is_empty() {
        return (Vec::new(), 0.0, 1.0);
    }
    let left = screens.iter().map(|s| s.rect[0]).min().unwrap_or(0);
    let top = screens.iter().map(|s| s.rect[1]).min().unwrap_or(0);
    let right = screens.iter().map(|s| s.rect[0] + s.rect[2]).max().unwrap_or(1);
    let bottom = screens.iter().map(|s| s.rect[1] + s.rect[3]).max().unwrap_or(1);
    // How many screens lie wholly left of (above) each: one gap per step.
    let col = |s: &Screen| screens.iter().filter(|o| o.rect[0] + o.rect[2] <= s.rect[0]).count();
    let row = |s: &Screen| screens.iter().filter(|o| o.rect[1] + o.rect[3] <= s.rect[1]).count();
    let cols = screens.iter().map(col).max().unwrap_or(0) as f32;
    let rows = screens.iter().map(row).max().unwrap_or(0) as f32;
    let max_w = (COLUMN_W * (cols + 1.0) + GAP * cols).min(300.0);
    let scale = ((max_w - GAP * cols) as f64 / (right - left).max(1) as f64).min((GROUP_H - GAP * rows) as f64 / (bottom - top).max(1) as f64);
    let rects: Vec<[f32; 4]> = screens
        .iter()
        .map(|s| {
            let x = ((s.rect[0] - left) as f64 * scale).round() as f32 + GAP * col(s) as f32;
            let y = ((s.rect[1] - top) as f64 * scale).round() as f32 + GAP * row(s) as f32;
            [x, y, (s.rect[2] as f64 * scale).round() as f32, (s.rect[3] as f64 * scale).round() as f32]
        })
        .collect();
    let width = rects.iter().map(|r| r[0] + r[2]).fold(0.0, f32::max);
    (rects, width, scale)
}

/// The group's plane: the strip's perspective, then the group tilted about its centre.
pub fn group_matrix(strip: [f32; 2], width: f32) -> M4 {
    M4::translate(strip[0] as f64, strip[1] as f64, 0.0)
        .mul(&css3d::perspective(520.0, [STRIP[0] as f64 * 0.5, STRIP[1] as f64 * 0.5]))
        .mul(&css3d::element([(STRIP[0] - width) as f64 * 0.5, 0.0], M4::rotate_x(TILT), [width as f64 * 0.5, GROUP_H as f64 * 0.5]))
}

/// Where a dragged screen lands: beside the screen it is nearest, edge to edge, its top
/// lined up when within a fifth of its height; never overlapping another.
pub fn snap(screens: &[Screen], index: usize, wanted: [i32; 2]) -> [i32; 2] {
    let me = &screens[index];
    let (w, h) = (me.rect[2], me.rect[3]);
    let overlaps = |x: i32, y: i32| {
        screens
            .iter()
            .enumerate()
            .any(|(i, o)| i != index && x < o.rect[0] + o.rect[2] && x + w > o.rect[0] && y < o.rect[1] + o.rect[3] && y + h > o.rect[1])
    };
    let line_up = |v: i32, edge: i32, size: i32, len: i32| {
        if (v - edge).abs() <= size / 5 { edge } else { v.clamp(edge - size + 1, edge + len - 1) }
    };
    let mut best: Option<([i32; 2], i64)> = None;
    for (i, o) in screens.iter().enumerate() {
        if i == index {
            continue;
        }
        let [ox, oy, ow, oh] = o.rect;
        let beside = line_up(wanted[1], oy, h, oh);
        let stacked = line_up(wanted[0], ox, w, ow);
        for spot in [[ox + ow, beside], [ox - w, beside], [stacked, oy + oh], [stacked, oy - h]] {
            if overlaps(spot[0], spot[1]) {
                continue;
            }
            let d = (spot[0] - wanted[0]) as i64 * (spot[0] - wanted[0]) as i64 + (spot[1] - wanted[1]) as i64 * (spot[1] - wanted[1]) as i64;
            if best.is_none_or(|(_, b)| d < b) {
                best = Some((spot, d));
            }
        }
    }
    best.map_or([me.rect[0], me.rect[1]], |(spot, _)| spot)
}

/// The next place on `side` for a screen that is moved by key: edge to edge with another, in line with it.
fn spot_beside(screens: &[Screen], index: usize, side: Side) -> Option<[i32; 2]> {
    let [x, y, w, h] = screens[index].rect;
    let others = || screens.iter().enumerate().filter(move |(i, _)| *i != index).map(|(_, screen)| screen.rect);
    let free = |spot: &[i32; 2]| others().all(|[ox, oy, ow, oh]| spot[0] >= ox + ow || spot[0] + w <= ox || spot[1] >= oy + oh || spot[1] + h <= oy);
    let spots = others().flat_map(|[ox, oy, ow, oh]| {
        let beside = [ox - w, ox + ow].into_iter().flat_map(move |x| [oy, oy + oh - h].map(|y| [x, y]));
        beside.chain([oy - h, oy + oh].into_iter().flat_map(move |y| [ox, ox + ow - w].map(|x| [x, y])))
    });
    let way = |spot: &[i32; 2]| side.of([x, y], *spot);
    spots.filter(free).filter(|spot| way(spot).0 > 0).min_by_key(|spot| (way(spot).1, way(spot).0))
}

/// The screen on `side` of the one at `index`.
fn screen_beside(screens: &[Screen], index: usize, side: Side) -> Option<usize> {
    let middle = |r: [i32; 4]| [r[0] + r[2] / 2, r[1] + r[3] / 2];
    let way = |i: &usize| side.of(middle(screens[index].rect), middle(screens[*i].rect));
    (0..screens.len()).filter(|i| way(i).0 > 0).min_by_key(|i| (way(i).1, way(i).0))
}

fn percent_label(scale: f64) -> String {
    format!("{}%", (scale * 100.0).round() as i32)
}

impl Shell {
    pub(crate) fn displays_shown(&self) -> Displays {
        match self.panel_source(Panel::Displays) {
            Source::Live => self.system.displays.clone(),
            _ => self.demo.displays.clone(),
        }
    }

    /// The chosen screen's index: the user's pick while it is still there, else the host's.
    pub(crate) fn display_selected(&self, d: &Displays) -> usize {
        self.card
            .displays
            .selected
            .as_ref()
            .and_then(|name| d.screens.iter().position(|s| s.name == *name))
            .unwrap_or(d.selected.min(d.screens.len().saturating_sub(1)))
    }

    fn displays_sections(&self) -> Vec<(Section, f32)> {
        let mut s = vec![(Section::Head, 40.0), (Section::Arrangement, 118.0)];
        if !self.displays_shown().screens.is_empty() {
            s.push((Section::Screen, 136.0));
        }
        s.extend([(Section::Model, 79.0), (Section::Foot, 56.0)]);
        s
    }

    pub fn displays_height(&self) -> f32 {
        panels::height(&self.displays_sections().iter().map(|(_, h)| *h).collect::<Vec<_>>(), 12.0)
    }

    pub fn draw_displays(&mut self, c: &mut Canvas, card: [f32; 4], corner: Corner) {
        let x0 = card[0];
        let data = self.control_data();
        let d = self.displays_with_held();
        let held = self.card.displays.held.is_some();
        let selected = self.display_selected(&d);
        for (section, top, _) in panels::place(corner, card, &self.displays_sections(), Section::Foot, 12.0) {
            match section {
                Section::Head => self.panel_head(c, x0, top, "Displays", HeadEnd::None),
                Section::Arrangement => self.draw_arrangement(c, x0, top, &d, selected),
                Section::Screen => self.draw_screen(c, x0, top, &d.screens[selected]),
                Section::Model => {
                    let track = [x0 + pad::CARD, top, width::PLATE, 58.0];
                    let segs = widgets::segment_rects(track, 3, 3.0, 3.0, 52.0, None);
                    let chosen = MODELS.iter().position(|m| m.0 == d.model).unwrap_or(0);
                    widgets::segmented(c, "model", track, 13.0, Tone::Plate, &segs, 10.0, chosen, Tone::Chosen);
                    for (i, ((_, label, icon, _), r)) in MODELS.iter().zip(segs).enumerate() {
                        let color = if i == chosen { Tone::Text } else { Tone::Quiet };
                        c.icon_with(&format!("model.{i}.icon"), icon, r[0] + (r[2] - 20.0) * 0.5, r[1] + 8.0, &[(Tone::Quiet, color)]);
                        widgets::centred_text(c, &format!("model.{i}"), label, [r[0], r[1] + 29.0, r[2], 15.0], text::DETAIL, 500, paint(color));
                        self.card.hits.push(Target::DisplayModel(i), r);
                        self.card.hits.round(r, 10.0);
                    }
                    c.text("model.detail", if held { HELD } else { MODELS[chosen].3 }, x0 + 20.0, top + 64.0, text::DETAIL, 400, 0.0, Tone::Quiet.rgba());
                }
                Section::Foot => self.draw_foot(c, x0, top, corner, &data.date, false),
            }
        }
    }

    fn draw_arrangement(&mut self, c: &mut Canvas, x0: f32, top: f32, d: &Displays, selected: usize) {
        let plate = [x0 + pad::CARD, top, width::PLATE, 118.0];
        c.plate("arrangement", plate, corner::PLATE, Tone::Well);
        let (mut rects, width, _) = slab_layout(&d.screens);
        let drag = self.card.displays.drag;
        if let Some(DisplayDrag::Slab { index, from, to, moved: true }) = drag
            && let Some(r) = rects.get_mut(index)
        {
            r[0] += (to[0] - from[0]) as f32;
            r[1] += ((to[1] - from[1]) / TILT.to_radians().cos()) as f32;
        }
        let m = group_matrix([plate[0], plate[1] + 16.0], width);
        // Painter's order: the dragged slab last, so it passes over the others.
        let mut order: Vec<usize> = (0..rects.len()).collect();
        if let Some(DisplayDrag::Slab { index, .. }) = drag {
            order.retain(|i| *i != index);
            order.push(index);
        }
        self.card.displays.slabs = vec![[0.0; 4]; rects.len()];
        for i in order {
            let [sx, sy, sw, sh] = rects[i];
            let chosen = i == selected;
            let (face, edge, light) = if chosen { (Tone::ArtSlabChosen, Tone::ArtSlabChosenEdge, 0.08) } else { (Tone::ArtSlab, Tone::ArtSlabEdge, 0.05) };
            let at = m.mul(&M4::translate(sx as f64, sy as f64, 0.0));
            // `box-shadow: 0 4px 0 <edge>`: the slab's thickness, under its face.
            let under = at.mul(&M4::translate(0.0, 4.0, 0.0));
            self.projected(c, &format!("slab.{i}.edge"), &under, sw, sh, |r| PanelInstance::fill(r, 4.0, paint(edge)), Some(paint(edge)));
            self.projected(c, &format!("slab.{i}"), &at, sw, sh, |r| PanelInstance::fill(r, 4.0, paint(face)), Some(paint(face)));
            let mut white = Tone::White.rgba();
            white[3] = light;
            self.projected(c, &format!("slab.{i}.light"), &at, sw, sh, |r| PanelInstance::inset(r, 4.0, 0.0, 1.0, 0.0, white), None);
            if Look::worn().more {
                let round = if chosen { Edge::Chosen } else { Edge::Plain };
                self.projected(c, &format!("slab.{i}.round"), &at, sw, sh, |r| PanelInstance::outline(r, 4.0, round.width(), round.tone().rgba()), None);
            }
            let bounds = css3d::bounds(&at.corners(sw as f64, sh as f64));
            self.card.displays.slabs[i] = bounds;
            self.card.hits.push(Target::DisplaySlab(i), bounds);
            self.card.hits.round(bounds, 4.0);
            if matches!(&self.card.displays.held, Some(Held::Slab { name, .. }) if *name == d.screens[i].name) {
                self.draw_ways(c, &d.screens, i, bounds);
            }
            if d.screens[i].orb && !matches!(drag, Some(DisplayDrag::Dot { .. })) {
                let dot = at.mul(&M4::translate((sw - 13.0) as f64, (sh - 13.0) as f64, 0.0));
                self.projected(c, &format!("slab.{i}.orb"), &dot, 9.0, 9.0, |r| PanelInstance::fill(r, 4.5, Tone::Card.rgba()), Some(Tone::Card.rgba()));
                self.projected(c, &format!("slab.{i}.orb.ring"), &dot, 9.0, 9.0, |r| PanelInstance::ring(r, 4.5, 1.3, Tone::Text.rgba()), None);
                let b = css3d::bounds(&dot.corners(9.0, 9.0));
                let around = [b[0] - 6.0, b[1] - 6.0, b[2] + 12.0, b[3] + 12.0];
                self.card.hits.push(Target::DisplayDot, around);
                self.card.hits.round([b[0] - 1.0, b[1] - 1.0, b[2] + 2.0, b[3] + 2.0], 6.0);
                if matches!(self.card.displays.held, Some(Held::Dot { .. })) {
                    self.draw_ways(c, &d.screens, i, b);
                }
            }
        }
        if let Some(DisplayDrag::Dot { to, .. }) = drag {
            let r = [to[0] as f32 - 4.5, to[1] as f32 - 4.5, 9.0, 9.0];
            c.plate("orb.dragged", r, 4.5, Tone::Card);
            c.panel("orb.dragged.ring", "ring", PanelInstance::ring(r, 4.5, 1.3, widgets::with_canvas_alpha(c, Tone::Text.rgba())), None);
        }
        // The names, flat in a row under the slabs, each as wide as its slab.
        let mut by_x: Vec<usize> = (0..d.screens.len()).collect();
        by_x.sort_by_key(|i| (d.screens[*i].rect[0], d.screens[*i].rect[1]));
        let (base, ..) = slab_layout(&d.screens);
        let total: f32 = by_x.iter().map(|i| base[*i][2]).sum::<f32>() + GAP * (by_x.len() as f32 - 1.0).max(0.0);
        let mut x = plate[0] + (width::PLATE - total) * 0.5;
        for i in by_x {
            let w = base[i][2];
            let color = paint(if i == selected { Tone::Text } else { Tone::Quiet });
            widgets::centred_text(c, &format!("slab.{i}.label"), &d.screens[i].label, [x, top + 84.0, w, 15.0], text::DETAIL, 400, color);
            x += w + GAP;
        }
    }

    /// An arrow on each side something picked up can go to.
    fn draw_ways(&self, c: &mut Canvas, screens: &[Screen], index: usize, [x, y, w, h]: [f32; 4]) {
        let slab = matches!(self.card.displays.held, Some(Held::Slab { .. }));
        let (off, _) = widgets::ring_size();
        let ink = spatil_hud::hudlog::hex(Tone::AccentLine.rgba());
        for side in Side::ALL {
            let goes = if slab { spot_beside(screens, index, side).is_some() } else { screen_beside(screens, index, side).is_some() };
            if !goes {
                continue;
            }
            let (at, points) = match side {
                Side::Left => ([x - off - 8.0, y + h * 0.5 - 5.0], "5,0 5,10 0,5"),
                Side::Right => ([x + w + off - 2.0, y + h * 0.5 - 5.0], "5,0 5,10 10,5"),
                Side::Up => ([x + w * 0.5 - 5.0, y - off - 8.0], "0,5 10,5 5,0"),
                Side::Down => ([x + w * 0.5 - 5.0, y + h + off - 2.0], "0,5 10,5 5,10"),
            };
            let arrow = format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10" viewBox="0 0 10 10"><polygon points="{points}" fill="{ink}"/></svg>"#);
            c.svg(&format!("held.{side:?}"), arrow, [at[0], at[1], 10.0, 10.0]);
        }
    }

    /// The screens as they would be if what is picked up were put down.
    fn displays_with_held(&self) -> Displays {
        let mut d = self.displays_shown();
        match &self.card.displays.held {
            Some(Held::Slab { name, place }) => {
                if let Some(screen) = d.screens.iter_mut().find(|screen| screen.name == *name) {
                    [screen.rect[0], screen.rect[1]] = *place;
                }
            }
            Some(Held::Dot { over }) => d.screens.iter_mut().for_each(|screen| screen.orb = screen.name == *over),
            None => {}
        }
        d
    }

    pub(crate) fn display_name(&self, i: usize) -> Option<String> {
        self.displays_shown().screens.get(i).map(|screen| screen.name.clone())
    }

    pub(crate) fn displays_chosen(&self) -> Vec<Target> {
        let d = self.displays_shown();
        let scale = d.screens.get(self.display_selected(&d)).and_then(|screen| SCALES.iter().position(|s| (s - screen.scale).abs() < 0.01));
        let model = MODELS.iter().position(|m| m.0 == d.model);
        [Some(Target::DisplaySlab(self.display_selected(&d))), scale.map(Target::DisplayScale), model.map(Target::DisplayModel)].into_iter().flatten().collect()
    }

    /// Enter on a screen chooses it and picks it up; on the dot it picks up the orb. One screen can go nowhere.
    pub(crate) fn pick_up_display(&mut self, target: &Target) {
        let d = self.displays_shown();
        let several = d.screens.len() > 1;
        match target {
            Target::DisplaySlab(i) => {
                let Some(screen) = d.screens.get(*i) else { return };
                self.card.displays.selected = Some(screen.name.clone());
                self.card.displays.held = several.then(|| Held::Slab { name: screen.name.clone(), place: [screen.rect[0], screen.rect[1]] });
            }
            _ => self.card.displays.held = d.screens.iter().find(|screen| screen.orb && several).map(|screen| Held::Dot { over: screen.name.clone() }),
        }
    }

    /// True: the key was for what is picked up.
    pub(crate) fn held_display_key(&mut self, key: PanelKey) -> bool {
        let Some(held) = self.card.displays.held.clone() else { return false };
        let d = self.displays_with_held();
        let at = |name: &str| d.screens.iter().position(|screen| screen.name == name);
        let side = match key {
            PanelKey::Left => Side::Left,
            PanelKey::Right => Side::Right,
            PanelKey::Up => Side::Up,
            PanelKey::Down => Side::Down,
            PanelKey::Press => {
                self.card.displays.held = None;
                let was = self.displays_shown();
                match held {
                    Held::Slab { name, place } if was.screens.iter().any(|s| s.name == name && [s.rect[0], s.rect[1]] != place) => {
                        self.display_request(DisplayRequest::Move(name, place));
                    }
                    Held::Dot { over } if was.screens.iter().any(|s| s.name == over && !s.orb) => self.display_request(DisplayRequest::Orb(over)),
                    _ => {}
                }
                return true;
            }
            // Going elsewhere leaves it where it was.
            PanelKey::Next | PanelKey::Previous => {
                self.card.displays.held = None;
                return false;
            }
            PanelKey::Delete | PanelKey::Menu => return true,
        };
        self.card.displays.held = Some(match held {
            Held::Slab { name, place } => {
                let place = at(&name).and_then(|i| spot_beside(&d.screens, i, side)).unwrap_or(place);
                Held::Slab { name, place }
            }
            Held::Dot { over } => Held::Dot { over: at(&over).and_then(|i| screen_beside(&d.screens, i, side)).map_or(over, |i| d.screens[i].name.clone()) },
        });
        true
    }

    fn draw_screen(&mut self, c: &mut Canvas, x0: f32, top: f32, screen: &Screen) {
        widgets::group(c, "screen.group", x0, top, 136.0);
        c.text("screen.name", &screen.label, x0 + 28.0, top + 9.5, text::NORMAL, 500, 0.0, Tone::Text.rgba());
        c.text("screen.mode", &screen.mode, x0 + 28.0, top + 27.5, text::DETAIL, 400, 0.0, Tone::Quiet.rgba());
        let row = top + 48.0;
        let track = [x0 + 58.0, row + 17.0, 250.0, 6.0];
        // A monitor that doesn't answer DDC: the row at half strength, not draggable.
        let saved = c.alpha;
        if screen.brightness.is_none() {
            c.alpha *= 0.5;
        }
        c.icon("brightness.icon", "brightness", x0 + 28.0, row + 11.0);
        let value = screen.brightness.unwrap_or(0.0);
        widgets::slider(c, "brightness", track, value);
        if screen.brightness.is_some() {
            self.card.hits.push(Target::Slider(Slider::Display), [track[0] - 8.0, row, track[2] + 16.0, 40.0]);
            self.card.hits.round(panels::slider_ring(track), 10.0);
            let pct = format!("{}%", (value * 100.0).round() as i32);
            let w = c.measure(&pct, text::DETAIL, 400, 0.0);
            c.text("brightness.percent", &pct, x0 + 352.0 - w, row + 12.5, text::DETAIL, 400, 0.0, Tone::Quiet.rgba());
        }
        c.alpha = saved;
        let row = top + 88.0;
        c.text("scale.label", "Scale", x0 + 28.0, row + 13.0, text::NORMAL, 400, 0.0, Tone::Text.rgba());
        let track = [x0 + 158.0, row + 7.0, 194.0, 30.0];
        let segs = widgets::segment_rects(track, 4, 2.0, 2.0, 26.0, None);
        let chosen = SCALES.iter().position(|s| (s - screen.scale).abs() < 0.01);
        widgets::segmented(c, "scale", track, 9.0, Tone::Card, &segs, 7.0, chosen.unwrap_or(usize::MAX), Tone::Chosen);
        for (i, (scale, r)) in SCALES.iter().zip(segs).enumerate() {
            let color = paint(if Some(i) == chosen { Tone::Text } else { Tone::Quiet });
            widgets::centred_text(c, &format!("scale.{i}"), &percent_label(*scale), r, text::DETAIL, 500, color);
            self.card.hits.push(Target::DisplayScale(i), r);
            self.card.hits.round(r, 7.0);
        }
    }

    /// A press on a slab or the dot starts a drag; a slab released without moving is chosen.
    pub fn displays_press(&mut self, target: &Target, point: crate::geom::Point) {
        let at = [point.x, point.y];
        self.card.displays.held = None;
        self.card.displays.drag = match target {
            Target::DisplaySlab(index) => Some(DisplayDrag::Slab { index: *index, from: at, to: at, moved: false }),
            Target::DisplayDot => Some(DisplayDrag::Dot { from: at, to: at }),
            _ => None,
        };
    }

    pub fn displays_motion(&mut self, point: crate::geom::Point) {
        let at = [point.x, point.y];
        let single = self.displays_shown().screens.len() < 2;
        match self.card.displays.drag.as_mut() {
            Some(DisplayDrag::Slab { from, to, moved, .. }) => {
                *to = at;
                *moved |= !single && ((at[0] - from[0]).hypot(at[1] - from[1]) > DRAG_START);
            }
            Some(DisplayDrag::Dot { to, .. }) => *to = at,
            None => {}
        }
    }

    /// Ends a drag: a click chooses, a moved slab snaps and moves, the dot moves the orb.
    pub fn displays_release(&mut self) -> bool {
        let Some(drag) = self.card.displays.drag.take() else { return false };
        let d = self.displays_shown();
        match drag {
            DisplayDrag::Slab { index, moved: false, .. } => {
                self.card.displays.selected = d.screens.get(index).map(|s| s.name.clone());
            }
            DisplayDrag::Slab { index, from, to, moved: true } => {
                let (_, _, scale) = slab_layout(&d.screens);
                let Some(screen) = d.screens.get(index) else { return true };
                let dx = (to[0] - from[0]) / scale;
                let dy = (to[1] - from[1]) / TILT.to_radians().cos() / scale;
                let wanted = [screen.rect[0] + dx.round() as i32, screen.rect[1] + dy.round() as i32];
                let place = snap(&d.screens, index, wanted);
                if place != [screen.rect[0], screen.rect[1]] {
                    self.display_request(DisplayRequest::Move(screen.name.clone(), place));
                }
            }
            DisplayDrag::Dot { to, .. } => {
                let over = self.card.displays.slabs.iter().position(|r| widgets::inside(*r, (to[0], to[1])));
                if let Some(screen) = over.and_then(|i| d.screens.get(i)).filter(|s| !s.orb) {
                    self.display_request(DisplayRequest::Orb(screen.name.clone()));
                }
            }
        }
        true
    }

    pub fn displays_activate(&mut self, target: Target) {
        let d = self.displays_shown();
        let Some(screen) = d.screens.get(self.display_selected(&d)) else { return };
        match target {
            Target::DisplayScale(i) => {
                if let Some(scale) = SCALES.get(i) {
                    self.display_request(DisplayRequest::Scale(screen.name.clone(), *scale));
                }
            }
            Target::DisplayModel(i) => {
                if let Some((model, ..)) = MODELS.get(i) {
                    self.display_request(DisplayRequest::Model(*model));
                }
            }
            other => self.card_activate(other),
        }
    }

    /// The selected screen's brightness, for the slider.
    pub(crate) fn display_brightness(&self) -> f32 {
        let d = self.displays_shown();
        d.screens.get(self.display_selected(&d)).and_then(|s| s.brightness).unwrap_or(0.0)
    }

    pub(crate) fn set_display_brightness(&mut self, value: f32) {
        let d = self.displays_shown();
        if let Some(screen) = d.screens.get(self.display_selected(&d)).filter(|s| s.brightness.is_some()) {
            self.display_request(DisplayRequest::Brightness(screen.name.clone(), value));
        }
    }

    /// Live: asks the host. Demo: changes the sample and logs what would happen.
    fn display_request(&mut self, request: DisplayRequest) {
        if self.panel_source(Panel::Displays) == Source::Live {
            self.ask(Request::Display(request));
            return;
        }
        let d = &mut self.demo.displays;
        match &request {
            DisplayRequest::Move(name, [x, y]) => {
                if let Some(s) = d.screens.iter_mut().find(|s| s.name == *name) {
                    s.rect[0] = *x;
                    s.rect[1] = *y;
                }
            }
            DisplayRequest::Brightness(name, v) => {
                if let Some(s) = d.screens.iter_mut().find(|s| s.name == *name) {
                    s.brightness = Some(*v);
                }
            }
            DisplayRequest::Scale(name, v) => {
                if let Some(s) = d.screens.iter_mut().find(|s| s.name == *name) {
                    s.scale = *v;
                }
            }
            DisplayRequest::Orb(name) => {
                for s in d.screens.iter_mut() {
                    s.orb = s.name == *name;
                }
            }
            DisplayRequest::Model(model) => d.model = *model,
        }
        if !matches!(request, DisplayRequest::Brightness(..)) {
            crate::sample::log(&format!("displays: {request:?}"));
        }
    }
}

#[cfg(test)]
#[path = "../tests/panels/displays.rs"]
mod tests;
