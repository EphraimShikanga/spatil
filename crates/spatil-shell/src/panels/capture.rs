//! The Capture panel, with the targets' CSS 3D art.

use spatil_config::Corner;
use spatil_hud::canvas::{Align, Canvas};
use spatil_hud::css3d::{self, M4};
use spatil_hud::render::panel::PanelInstance;
use spatil_hud::tone::{Edge, Tone, paint};
use spatil_hud::widgets::{self, over, with_canvas_alpha};

use crate::card::Target;
use crate::sample::{CaptureKind, CaptureTarget, DELAYS, DELAYS_S, Sound, Source};
use crate::system::Request;
use crate::panels::{self, HeadEnd};
use crate::Shell;

const GAP: f32 = 12.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Section {
    Head,
    Kind,
    Targets,
    Options,
    Primary,
    Foot,
}

/// The design's line, and its word for a workspace, for its fixture.
const HINT: &str = "Then click the window you want · Print skips this panel · saved to ~/Pictures/Spatil";
const DESIGN_WORKSPACE: &str = "A constellation";

/// What the button leads to, and what happens then.
fn leads_to(target: CaptureTarget) -> (&'static str, &'static str) {
    match target {
        CaptureTarget::Window => ("Choose a window", "Point at it in the world and click, or use Tab and Enter"),
        CaptureTarget::Area => ("Choose an area", "Drag a box, or use the arrows and Enter"),
        CaptureTarget::Workspace => ("Choose a workspace", "Point at it in the world and click, or use Tab and Enter"),
        CaptureTarget::View => ("Take screenshot", "This whole screen, without this card. The Print key does it at once"),
    }
}

/// The same for a recording.
fn records(target: CaptureTarget) -> (&'static str, &'static str) {
    match target {
        CaptureTarget::Window => ("Choose a window", "It is recorded wherever you go. Stop it from the orb"),
        CaptureTarget::Area => ("Choose an area", "Drag a box, or use the arrows and Enter. Stop it from the orb"),
        CaptureTarget::Workspace | CaptureTarget::View => ("Start recording", "This whole screen. Stop it from the orb"),
    }
}

const BY_PROCESSOR: &str = "The processor makes the video, which uses more power";
const HINT_LINE: f32 = 15.0;

/// Every place the keys can be, a row each from top to bottom.
fn stops(kind: CaptureKind) -> Vec<Vec<Target>> {
    let switch = vec![Target::CaptureKind(0), Target::CaptureKind(1)];
    let what = |targets: &[usize]| targets.iter().map(|i| Target::CaptureTarget(*i)).collect::<Vec<_>>();
    let alone = |target: Target| vec![target];
    match kind {
        CaptureKind::Screenshot => vec![
            switch,
            what(&[0, 1]),
            what(&[2, 3]),
            alone(Target::CaptureDelay),
            alone(Target::CaptureCursor),
            alone(Target::CaptureClipboard),
            alone(Target::CapturePrimary),
        ],
        CaptureKind::Recording => vec![
            switch,
            what(&[0, 1, 3]),
            alone(Target::CaptureDelay),
            alone(Target::CaptureCursor),
            (0..Sound::ALL.len()).map(Target::CaptureSound).collect(),
            alone(Target::CapturePrimary),
        ],
    }
}

/// What tests call a place.
fn name_of(target: &Target) -> String {
    match target {
        Target::CaptureKind(0) => "screenshot".into(),
        Target::CaptureKind(_) => "recording".into(),
        Target::CaptureTarget(i) => CaptureTarget::ALL[*i].key().into(),
        Target::CaptureDelay => "delay".into(),
        Target::CaptureCursor => "cursor".into(),
        Target::CaptureClipboard => "clipboard".into(),
        Target::CaptureSound(i) => format!("sound {}", Sound::ALL[*i].key()),
        _ => "button".into(),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PanelKey {
    Next,
    Previous,
    Left,
    Right,
    Up,
    Down,
    Press,
}

/// Where `key` leads from `at`. Up and down into a row of several is to the `chosen` one of it.
fn led_to(rows: &[Vec<Target>], at: &Target, chosen: &[Target], key: PanelKey) -> Target {
    let Some((row, column)) = rows.iter().enumerate().find_map(|(row, stops)| Some((row, stops.iter().position(|stop| stop == at)?))) else {
        return Target::CapturePrimary;
    };
    let all: Vec<&Target> = rows.iter().flatten().collect();
    let place = all.iter().position(|stop| *stop == at).unwrap_or(0);
    let into = |row: usize| {
        let stops = &rows[row];
        let same = stops.len() == rows.get(row + 1).map_or(0, Vec::len) || stops.len() == row.checked_sub(1).map_or(0, |before| rows[before].len());
        let known = stops.iter().find(|stop| chosen.contains(stop)).filter(|_| !same);
        known.unwrap_or(&stops[column.min(stops.len() - 1)]).clone()
    };
    match key {
        PanelKey::Next => all[(place + 1) % all.len()].clone(),
        PanelKey::Previous => all[(place + all.len() - 1) % all.len()].clone(),
        PanelKey::Left => rows[row][column.saturating_sub(1)].clone(),
        PanelKey::Right => rows[row][(column + 1).min(rows[row].len() - 1)].clone(),
        PanelKey::Up if row > 0 => into(row - 1),
        PanelKey::Down if row + 1 < rows.len() => into(row + 1),
        _ => at.clone(),
    }
}

impl Shell {
    fn recording_side(&self) -> bool {
        self.capture.kind == CaptureKind::Recording
    }

    /// What the side in front is set to: what, the delay and the cursor.
    fn capture_side(&mut self) -> (&mut CaptureTarget, &mut usize, &mut bool) {
        let cap = &mut self.capture;
        match cap.kind {
            CaptureKind::Screenshot => (&mut cap.target, &mut cap.delay, &mut cap.cursor),
            CaptureKind::Recording => (&mut cap.video.target, &mut cap.video.delay, &mut cap.video.cursor),
        }
    }

    fn capture_chosen(&self) -> Vec<Target> {
        let cap = &self.capture;
        let target = if self.recording_side() { cap.video.target } else { cap.target };
        let at = |target: CaptureTarget| CaptureTarget::ALL.iter().position(|t| *t == target).unwrap_or(0);
        let sound = Sound::ALL.iter().position(|sound| *sound == cap.video.sound).unwrap_or(0);
        vec![Target::CaptureKind(self.recording_side() as usize), Target::CaptureTarget(at(target)), Target::CaptureSound(sound)]
    }

    pub(crate) fn capture_take_keys(&mut self) {
        // While one runs there is only one thing to do here.
        let stop = self.recording_side() && self.recording.is_some();
        self.card.capture_at = Some(if stop { Target::CapturePrimary } else { self.capture_chosen()[1].clone() });
    }

    /// A key for the panel. Choosing what to capture leads on to the button, so Enter twice takes it.
    pub fn panel_key(&mut self, key: PanelKey) {
        let Some(at) = self.card.capture_at.clone() else { return };
        if key != PanelKey::Press {
            self.card.capture_at = Some(led_to(&stops(self.capture.kind), &at, &self.capture_chosen(), key));
            return;
        }
        self.capture_activate(at.clone());
        if matches!(at, Target::CaptureTarget(_)) {
            self.card.capture_at = Some(Target::CapturePrimary);
        }
    }

    /// For tests: what the panel is set to, and where everything in it is.
    pub fn capture_report(&self) -> serde_json::Value {
        let set = &self.capture;
        let shown = self.card.shows(crate::card::Panel::Capture);
        let stops = stops(set.kind).concat();
        let places: serde_json::Map<String, serde_json::Value> =
            stops.iter().map(|stop| (name_of(stop), serde_json::json!(self.card_target_rect(stop).filter(|_| shown)))).collect();
        serde_json::json!({
            "side": if self.recording_side() { "recording" } else { "screenshot" },
            "target": set.target.key(),
            "delay": self.capture_delay_s(),
            "cursor": set.cursor,
            "clipboard": set.clipboard,
            "video": {
                "target": set.video.target.key(),
                "delay": self.video_delay_s(),
                "cursor": set.video.cursor,
                "sound": set.video.sound.key(),
            },
            "remark": self.capture_remark(),
            "keys_at": self.card.capture_at.as_ref().filter(|_| self.panel_has_keys()).map(name_of),
            "places": places,
        })
    }

    fn capture_live(&self) -> bool {
        self.sources.capture == Source::Live
    }

    /// The button, and the line under it.
    fn capture_primary(&self) -> (String, String) {
        let cap = &self.capture;
        let (button, hint) = match &self.recording {
            _ if !self.capture_live() => (cap.kind.primary(), HINT),
            Some(running) if self.recording_side() => return ("Stop recording".into(), running.says()),
            _ if self.recording_side() => records(cap.video.target),
            _ => leads_to(cap.target),
        };
        (button.into(), hint.into())
    }

    /// A line more under the hint, on the side that records.
    fn capture_remark(&self) -> Option<&'static str> {
        (self.capture_live() && self.recording_side() && self.capture.video.by_processor).then_some(BY_PROCESSOR)
    }

    fn capture_hint_lines(&self) -> usize {
        let font = self.theme.font.clone();
        spatil_hud::canvas::layout_flow(&[spatil_hud::canvas::Run::text(self.capture_primary().1, 400, [1.0; 4])], &font, 11.0, 348.0)
            .last()
            .map_or(1, |f| f.line + 1)
    }

    fn capture_sections(&self) -> Vec<(Section, f32)> {
        let one_row = self.capture_live() && self.recording_side();
        vec![
            (Section::Head, 40.0),
            (Section::Kind, 38.0),
            (Section::Targets, if one_row { 104.0 } else { 216.0 }),
            (Section::Options, 134.0),
            (Section::Primary, 42.0 + 6.0 + HINT_LINE * (self.capture_hint_lines() + self.capture_remark().iter().len()) as f32),
            (Section::Foot, 56.0),
        ]
    }

    pub fn capture_height(&self) -> f32 {
        panels::height(&self.capture_sections().iter().map(|(_, h)| *h).collect::<Vec<_>>(), GAP)
    }

    pub fn draw_capture(&mut self, c: &mut Canvas, card: [f32; 4], corner: Corner) {
        let x0 = card[0];
        let date = self.control_data().date;
        let cap = self.capture.clone();
        let video = self.capture_live() && self.recording_side();
        let (delay, cursor) = if video { (cap.video.delay, cap.video.cursor) } else { (cap.delay, cap.cursor) };
        for (section, top, _) in panels::place(corner, card, &self.capture_sections(), Section::Foot, GAP) {
            match section {
                Section::Head => self.panel_head(c, x0, top, "Capture", HeadEnd::None),
                Section::Kind => {
                    let track = [x0 + 16.0, top, 348.0, 38.0];
                    let segs = widgets::segment_rects(track, 2, 3.0, 3.0, 32.0, None);
                    let chosen = (cap.kind == CaptureKind::Recording) as usize;
                    widgets::segmented(c, "kind", track, 12.0, Tone::Plate, &segs, 9.0, chosen, Tone::Chosen);
                    for (i, (label, r)) in ["Screenshot", "Recording"].iter().zip(segs).enumerate() {
                        let color = paint(if i == chosen { Tone::Text } else { Tone::Quiet });
                        widgets::centred_text(c, &format!("kind.{i}"), label, r, 12.0, 500, color);
                        self.card.hits.push(Target::CaptureKind(i), r);
                    }
                }
                Section::Targets => {
                    let shown: &[CaptureTarget] = if video { &CaptureTarget::TO_RECORD } else { &CaptureTarget::ALL };
                    for (at, target) in shown.iter().copied().enumerate() {
                        let i = CaptureTarget::ALL.iter().position(|t| *t == target).unwrap_or(0);
                        let rect = match video {
                            true => [x0 + 16.0 + 119.0 * at as f32, top, 110.0, 104.0],
                            false => [x0 + 16.0 + 178.0 * (at % 2) as f32, top + 112.0 * (at / 2) as f32, 170.0, 104.0],
                        };
                        let chosen = if video { cap.video.target } else { cap.target } == target;
                        let hover = self.hovering(&Target::CaptureTarget(i)) && !chosen;
                        let ring = chosen.then(|| (2.0, Tone::Text.rgba()));
                        widgets::card(c, &format!("target.{i}"), rect, 14.0, widgets::fill(Tone::Plate, hover), ring);
                        if chosen {
                            c.edge(rect, 14.0, Edge::Chosen);
                        }
                        self.draw_capture_art(c, i, target, rect);
                        let label = match target {
                            CaptureTarget::Workspace if !self.capture_live() => DESIGN_WORKSPACE,
                            _ => target.label(),
                        };
                        let w = c.measure(label, 12.0, 500, 0.0);
                        let color = paint(if chosen { Tone::Text } else { Tone::Soft });
                        c.text(&format!("target.{i}.label"), label, rect[0] + (rect[2] - w) * 0.5, rect[1] + 71.5, 12.0, 500, 0.0, color);
                        self.card.hits.push(Target::CaptureTarget(i), rect);
                    }
                }
                Section::Options => {
                    let group = [x0 + 16.0, top, 348.0, 134.0];
                    c.plate("options.group", group, 14.0, Tone::Plate);
                    // `border-bottom: 1px solid rgba(255,255,255,.05)` under the first two rows.
                    for (i, y) in [top + 44.0, top + 89.0].into_iter().enumerate() {
                        c.plate(&format!("options.divider.{i}"), [x0 + 16.0, y, 348.0, 1.0], 0.0, over(Tone::White, 0.05, Tone::Plate));
                    }
                    let (bh, _) = spatil_hud::text::css_box(&c.font, 12.5, 400);
                    let label_top = |row: f32| row + (44.0 - bh) * 0.5;
                    c.text("delay.label", "Delay", x0 + 28.0, label_top(top), 12.5, 400, 0.0, Tone::Text.rgba());
                    let hover = self.hovering(&Target::CaptureDelay);
                    let rect = widgets::dropdown(c, "delay.dropdown", x0 + 352.0, top + 8.0, 28.0, 8.0, Tone::Key, DELAYS[delay], 12.0, (10.0, 6.0, 8.0), ("chevron-down", 11.0), hover);
                    self.card.hits.push(Target::CaptureDelay, rect);
                    c.text("cursor.label", "Show the cursor", x0 + 28.0, label_top(top + 45.0), 12.5, 400, 0.0, Tone::Text.rgba());
                    self.switch_at(c, "cursor.switch", "capture-cursor", [x0 + 316.0, top + 57.0, 36.0, 20.0], cursor, Target::CaptureCursor);
                    if video {
                        self.draw_sound_row(c, x0, top + 90.0, label_top(top + 90.0), cap.video.sound);
                        continue;
                    }
                    c.text("clipboard.label", "Also copy to clipboard", x0 + 28.0, label_top(top + 90.0), 12.5, 400, 0.0, Tone::Text.rgba());
                    self.switch_at(c, "clipboard.switch", "capture-clipboard", [x0 + 316.0, top + 102.0, 36.0, 20.0], cap.clipboard, Target::CaptureClipboard);
                }
                Section::Primary => {
                    let rect = [x0 + 16.0, top, 348.0, 42.0];
                    let (primary, hint) = self.capture_primary();
                    widgets::button(c, "primary", rect, 12.0, widgets::Style::Primary, &primary, 13.0, 600, false);
                    self.card.hits.push(Target::CapturePrimary, rect);
                    c.paragraph("hint", &hint, x0 + 16.0, top + 48.0, 348.0, 11.0, 400, HINT_LINE, Tone::Quiet.rgba(), Align::Center);
                    if let Some(remark) = self.capture_remark() {
                        let under = top + 48.0 + HINT_LINE * self.capture_hint_lines() as f32;
                        c.paragraph("remark", remark, x0 + 16.0, under, 348.0, 11.0, 400, HINT_LINE, Tone::Quiet.rgba(), Align::Center);
                    }
                }
                Section::Foot => self.draw_foot(c, x0, top, corner, &date, false),
            }
        }
        if let Some(at) = self.card.capture_at.clone().filter(|_| self.panel_has_keys())
            && let Some([x, y, w, h]) = self.card.hits.whole_of(|t| *t == at)
        {
            self.card.scroll.wants(at.clone(), [x, y, w, h]);
            // Round what is there, not on it: one of the four may have a ring of its own.
            const OFF: f32 = 4.0;
            let (rect, accent) = ([x - OFF, y - OFF, w + 2.0 * OFF, h + 2.0 * OFF], self.params.accent_color);
            let radius = if matches!(at, Target::CaptureTarget(_) | Target::CapturePrimary) { 14.0 } else { 10.0 } + OFF;
            c.panel("keys.ring", "outline", PanelInstance::outline(rect, radius, 2.0, with_canvas_alpha(c, accent)), Some(accent));
        }
    }

    fn draw_sound_row(&mut self, c: &mut Canvas, x0: f32, top: f32, label: f32, sound: Sound) {
        c.text("sound.label", "Sound", x0 + 28.0, label, 12.5, 400, 0.0, Tone::Text.rgba());
        let track = [x0 + 90.0, top + 7.0, 262.0, 30.0];
        let segs = widgets::segment_rects(track, Sound::ALL.len(), 3.0, 2.0, 24.0, Some(&[46.0, 74.0, 84.0, 46.0]));
        let chosen = Sound::ALL.iter().position(|s| *s == sound).unwrap_or(0);
        widgets::segmented(c, "sound", track, 9.0, Tone::Groove, &segs, 7.0, chosen, Tone::Chosen);
        for (i, (sound, rect)) in Sound::ALL.into_iter().zip(segs).enumerate() {
            let color = paint(if i == chosen { Tone::Text } else { Tone::Quiet });
            widgets::centred_text(c, &format!("sound.{i}"), sound.label(), rect, 12.0, 500, color);
            self.card.hits.push(Target::CaptureSound(i), rect);
        }
    }

    /// Each target's little picture, in its 70x46 (or 80x46) box centred above the label.
    fn draw_capture_art(&mut self, c: &mut Canvas, i: usize, target: CaptureTarget, card: [f32; 4]) {
        let (top, middle) = (card[1] + 15.5, card[0] + card[2] * 0.5);
        match target {
            CaptureTarget::Window => {
                let (bx, by) = (middle - 35.0, top);
                let m = M4::translate(bx as f64, by as f64, 0.0)
                    .mul(&css3d::perspective(160.0, [35.0, 23.0]))
                    .mul(&css3d::element([9.0, 6.0], M4::rotate_y(-22.0), [26.0, 17.0]));
                self.projected(c, &format!("target.{i}.art"), &m, 52.0, 34.0, |r| PanelInstance::fill(r, 3.0, Tone::ArtWindow.rgba()), Some(Tone::ArtWindow.rgba()));
                self.projected(c, &format!("target.{i}.art.inset"), &m, 52.0, 34.0, |r| PanelInstance::inset(r, 3.0, 0.0, 6.0, 0.0, Tone::ArtWindowEdge.rgba()), None);
            }
            CaptureTarget::Area => {
                let (bx, by) = (middle - 35.0, top);
                let dashed = PanelInstance::border([bx + 8.0, by + 4.0, 54.0, 38.0], 3.0, 1.5, 15, Some((3.0, 1.5)), with_canvas_alpha(c, Tone::Quiet.rgba()));
                c.panel(&format!("target.{i}.art"), "border", dashed, None);
                let mark = |c: &mut Canvas, id: &str, rect: [f32; 4], sides: u8| {
                    let p = PanelInstance::border(rect, 0.0, 2.0, sides, None, with_canvas_alpha(c, Tone::Text.rgba()));
                    c.panel(id, "border", p, None);
                };
                mark(c, &format!("target.{i}.corner.0"), [bx + 4.0, by, 12.0, 12.0], 1 | 8);
                mark(c, &format!("target.{i}.corner.1"), [bx + 54.0, by + 34.0, 12.0, 12.0], 2 | 4);
            }
            CaptureTarget::Workspace => {
                let (bx, by) = (middle - 40.0, top);
                let p = M4::translate(bx as f64, by as f64, 0.0).mul(&css3d::perspective(160.0, [40.0, 23.0]));
                let side = |x: f64, deg: f64| p.mul(&css3d::element([x, 9.0], M4::rotate_y(deg), [12.0, 14.0]));
                self.projected(c, &format!("target.{i}.art.0"), &side(0.0, 32.0), 24.0, 28.0, |r| PanelInstance::fill(r, 2.0, Tone::ArtWindowAside.rgba()), Some(Tone::ArtWindowAside.rgba()));
                c.plate(&format!("target.{i}.art.1"), [bx + 27.0, by + 7.0, 26.0, 32.0], 2.0, Tone::ArtWindow);
                self.projected(c, &format!("target.{i}.art.2"), &side(56.0, -32.0), 24.0, 28.0, |r| PanelInstance::fill(r, 2.0, Tone::ArtWindowAside.rgba()), Some(Tone::ArtWindowAside.rgba()));
            }
            CaptureTarget::View => {
                let (bx, by) = (middle - 35.0, top);
                let screen = [bx, by, 70.0, 46.0];
                c.plate(&format!("target.{i}.art"), screen, 4.0, Tone::ArtGlass);
                let ring = PanelInstance::outline(screen, 4.0, 1.5, with_canvas_alpha(c, Tone::Quiet.rgba()));
                c.panel(&format!("target.{i}.art.ring"), "outline", ring, Some(Tone::Quiet.rgba()));
                let m = M4::translate(bx as f64, by as f64, 0.0)
                    .mul(&css3d::perspective(80.0, [35.0, 23.0]))
                    .mul(&css3d::element([-20.0, 24.0], M4::rotate_x(60.0), [55.0, 26.0]));
                let mut line = Tone::Text.rgba();
                line[3] = 0.45;
                self.projected(
                    c,
                    &format!("target.{i}.floor"),
                    &m,
                    110.0,
                    26.0,
                    |r| PanelInstance::grid(r, 0.0, 6.0, 1.0, line).over(Tone::ArtGlass.rgba()).clipped(screen, 4.0),
                    None,
                );
                c.plate(&format!("target.{i}.window"), [bx + 25.0, by + 8.0, 20.0, 13.0], 1.0, Tone::ArtWindow);
            }
        }
    }

    /// A `w`x`h` element in the plane of `m`, built by `make` from its local rect.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn projected(
        &mut self,
        c: &mut Canvas,
        id: &str,
        m: &M4,
        w: f32,
        h: f32,
        make: impl Fn([f32; 4]) -> PanelInstance,
        color: Option<[f32; 4]>,
    ) {
        let panel = make([0.0, 0.0, w, h]).projected(m.plane());
        let bounds = css3d::bounds(&m.corners(w as f64, h as f64));
        c.panel_logged(id, "projected", panel, bounds, color);
    }

    pub fn capture_activate(&mut self, target: Target) {
        // The keys go on from where the mouse was.
        if self.card.capture_at.is_some() {
            self.card.capture_at = Some(target.clone());
        }
        match target {
            Target::CaptureKind(i) => {
                self.capture.kind = if i == 0 { CaptureKind::Screenshot } else { CaptureKind::Recording };
            }
            Target::CaptureTarget(i) => {
                if let Some(t) = CaptureTarget::ALL.get(i) {
                    *self.capture_side().0 = *t;
                    self.capture_set();
                }
            }
            Target::CaptureDelay => {
                if let Some(anchor) = self.card_target_rect(&Target::CaptureDelay) {
                    let delay = *self.capture_side().1;
                    self.open_choice("capture-delay", &DELAYS, delay, anchor);
                }
            }
            Target::CaptureCursor => {
                let cursor = self.capture_side().2;
                *cursor = !*cursor;
                self.capture_set();
            }
            Target::CaptureClipboard => {
                self.capture.clipboard = !self.capture.clipboard;
                self.capture_set();
            }
            Target::CaptureSound(i) => {
                if let Some(sound) = Sound::ALL.get(i) {
                    self.capture.video.sound = *sound;
                    self.capture_set();
                }
            }
            Target::CapturePrimary if self.capture_live() && self.recording_side() => {
                if self.recording.is_some() {
                    return self.ask(Request::StopRecording);
                }
                self.close_orb();
                self.ask(Request::Record);
            }
            Target::CapturePrimary if self.capture_live() => {
                self.close_orb();
                self.ask(Request::Capture);
            }
            Target::CapturePrimary => {
                let cap = &self.capture;
                let does = match cap.kind {
                    CaptureKind::Screenshot => format!("take a screenshot of {}", cap.target.label().to_lowercase()),
                    CaptureKind::Recording => format!("record {}", cap.target.label().to_lowercase()),
                };
                let line = format!(
                    "{} of {} (delay {}, cursor {}, clipboard {})",
                    cap.kind.primary().to_lowercase(),
                    cap.target.label().to_lowercase(),
                    DELAYS[cap.delay],
                    cap.cursor,
                    cap.clipboard
                );
                self.would(&line, &does);
                self.close_orb();
            }
            _ => {}
        }
    }

    /// The host remembers what the panel was set to.
    fn capture_set(&mut self) {
        if self.capture_live() {
            self.ask(Request::SaveCapture);
        }
    }

    pub fn capture_delay_s(&self) -> u32 {
        DELAYS_S[self.capture.delay.min(DELAYS_S.len() - 1)]
    }

    pub fn video_delay_s(&self) -> u32 {
        DELAYS_S[self.capture.video.delay.min(DELAYS_S.len() - 1)]
    }

    /// The panel's other side, for the keys.
    pub fn show_recording_side(&mut self) {
        self.capture.kind = CaptureKind::Recording;
    }

    /// The panel's side for pictures.
    pub fn show_screenshot_side(&mut self) {
        self.capture.kind = CaptureKind::Screenshot;
    }

    /// As it was left; what nobody could have chosen stays as it is.
    pub fn set_capture(&mut self, target: &str, delay_s: u32, cursor: bool, clipboard: bool) {
        if let Some(target) = CaptureTarget::ALL.into_iter().find(|t| t.key() == target) {
            self.capture.target = target;
        }
        self.capture.delay = DELAYS_S.iter().position(|s| *s == delay_s).unwrap_or(0);
        (self.capture.cursor, self.capture.clipboard) = (cursor, clipboard);
    }

    /// The same for the side that records.
    pub fn set_recording(&mut self, target: &str, delay_s: u32, cursor: bool, sound: &str, by_processor: bool) {
        let video = &mut self.capture.video;
        if let Some(target) = CaptureTarget::TO_RECORD.into_iter().find(|t| t.key() == target) {
            video.target = target;
        }
        if let Some(sound) = Sound::ALL.into_iter().find(|s| s.key() == sound) {
            video.sound = sound;
        }
        video.delay = DELAYS_S.iter().position(|s| *s == delay_s).unwrap_or(0);
        (video.cursor, video.by_processor) = (cursor, by_processor);
    }

    /// A dropdown's choice from the HUD menu.
    pub fn choice_made(&mut self, name: &str, index: usize) {
        match name {
            "capture-delay" if index < DELAYS.len() => {
                crate::sample::log(&format!("capture delay {}", DELAYS[index]));
                *self.capture_side().1 = index;
                self.capture_set();
            }
            other => tracing::debug!("no dropdown called {other}"),
        }
    }
}

#[cfg(test)]
#[path = "../tests/panels/capture.rs"]
mod tests;
