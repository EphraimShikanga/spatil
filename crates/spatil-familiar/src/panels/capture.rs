//! The Capture panel, with the targets' CSS 3D art.

use spatil_config::Corner;
use spatil_hud::canvas::{Align, Canvas};
use spatil_hud::css3d::{self, M4};
use spatil_hud::render::panel::PanelInstance;
use spatil_hud::widgets::{self, hex, over, with_canvas_alpha};

use crate::card::Target;
use crate::sample::{CaptureKind, CaptureTarget, DELAYS, DELAYS_S, Source};
use crate::system::Request;
use crate::panels::{self, HeadEnd};
use crate::Familiar;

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

/// Every place the keys can be, from top to bottom.
const STOPS: [Target; 8] = [
    Target::CaptureTarget(0),
    Target::CaptureTarget(1),
    Target::CaptureTarget(2),
    Target::CaptureTarget(3),
    Target::CaptureDelay,
    Target::CaptureCursor,
    Target::CaptureClipboard,
    Target::CapturePrimary,
];
const DELAY: usize = 4;
const PRIMARY: usize = STOPS.len() - 1;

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

/// Where `key` leads from `at`: the four things to capture stand two by two, the rest in a column.
fn led_to(at: usize, key: PanelKey) -> usize {
    match (at, key) {
        (_, PanelKey::Next) => (at + 1) % STOPS.len(),
        (_, PanelKey::Previous) => (at + STOPS.len() - 1) % STOPS.len(),
        (0..DELAY, PanelKey::Left) => at & !1,
        (0..DELAY, PanelKey::Right) => at | 1,
        (0 | 1, PanelKey::Up) => at,
        (2 | 3, PanelKey::Up) => at - 2,
        (0 | 1, PanelKey::Down) => at + 2,
        (2 | 3, PanelKey::Down) => DELAY,
        (_, PanelKey::Up) => at - 1,
        (_, PanelKey::Down) => (at + 1).min(PRIMARY),
        _ => at,
    }
}

impl Familiar {
    pub(crate) fn capture_take_keys(&mut self) {
        self.card.capture_at = CaptureTarget::ALL.iter().position(|t| *t == self.capture.target);
    }

    /// A key for the panel. Choosing what to capture leads on to the button, so Enter twice takes it.
    pub fn panel_key(&mut self, key: PanelKey) {
        let Some(at) = self.card.capture_at else { return };
        if key != PanelKey::Press {
            self.card.capture_at = Some(led_to(at, key));
            return;
        }
        self.capture_activate(STOPS[at].clone());
        if at < DELAY {
            self.card.capture_at = Some(PRIMARY);
        }
    }

    /// For tests: what the panel is set to, and where everything in it is.
    pub fn capture_report(&self) -> serde_json::Value {
        let set = &self.capture;
        let shown = self.card.shows(crate::card::Panel::Capture);
        let places: Vec<_> = STOPS.iter().map(|target| self.card_target_rect(target).filter(|_| shown)).collect();
        serde_json::json!({
            "target": set.target.key(),
            "delay": self.capture_delay_s(),
            "cursor": set.cursor,
            "clipboard": set.clipboard,
            "keys_at": self.card.capture_at.filter(|_| self.panel_has_keys()),
            "places": places,
        })
    }

    fn capture_live(&self) -> bool {
        self.sources.capture == Source::Live
    }

    fn capture_hint(&self) -> &'static str {
        if self.capture_live() { leads_to(self.capture.target).1 } else { HINT }
    }

    fn capture_hint_lines(&self) -> usize {
        let font = self.theme.font.clone();
        spatil_hud::canvas::layout_flow(&[spatil_hud::canvas::Run::text(self.capture_hint(), 400, [1.0; 4])], &font, 11.0, 348.0)
            .last()
            .map_or(1, |f| f.line + 1)
    }

    fn capture_sections(&self) -> Vec<(Section, f32)> {
        // Recording isn't there yet, so there is nothing to switch between.
        let kind = (!self.capture_live()).then_some((Section::Kind, 38.0));
        let rest = [
            (Section::Targets, 216.0),
            (Section::Options, 134.0),
            (Section::Primary, 42.0 + 6.0 + 15.0 * self.capture_hint_lines() as f32),
            (Section::Foot, 56.0),
        ];
        [(Section::Head, 40.0)].into_iter().chain(kind).chain(rest).collect()
    }

    pub fn capture_height(&self) -> f32 {
        panels::height(&self.capture_sections().iter().map(|(_, h)| *h).collect::<Vec<_>>(), GAP)
    }

    pub fn draw_capture(&mut self, c: &mut Canvas, card: [f32; 4], corner: Corner) {
        let x0 = card[0];
        let date = self.control_data().date;
        let cap = self.capture.clone();
        for (section, top, _) in panels::place(corner, card, &self.capture_sections(), Section::Foot, GAP) {
            match section {
                Section::Head => self.panel_head(c, x0, top, "Capture", HeadEnd::None),
                Section::Kind => {
                    let track = [x0 + 16.0, top, 348.0, 38.0];
                    let segs = widgets::segment_rects(track, 2, 3.0, 3.0, 32.0, None);
                    let chosen = (cap.kind == CaptureKind::Recording) as usize;
                    widgets::segmented(c, "kind", track, 12.0, "#1D2128", &segs, 9.0, chosen, "#2E333B");
                    for (i, (label, r)) in ["Screenshot", "Recording"].iter().zip(segs).enumerate() {
                        let color = hex(if i == chosen { "#F2F4F8" } else { "#9AA3AF" });
                        widgets::centred_text(c, &format!("kind.{i}"), label, r, 12.0, 500, color);
                        self.card.hits.push(Target::CaptureKind(i), r);
                    }
                }
                Section::Targets => {
                    for (i, target) in CaptureTarget::ALL.into_iter().enumerate() {
                        let (col, row) = ((i % 2) as f32, (i / 2) as f32);
                        let rect = [x0 + 16.0 + 178.0 * col, top + 112.0 * row, 170.0, 104.0];
                        let chosen = cap.target == target;
                        let hover = self.hovering(&Target::CaptureTarget(i)) && !chosen;
                        let ring = chosen.then(|| (2.0, hex("#F2F4F8")));
                        widgets::card(c, &format!("target.{i}"), rect, 14.0, widgets::fill("#1D2128", hover), ring);
                        self.draw_capture_art(c, i, target, rect);
                        let label = match target {
                            CaptureTarget::Workspace if !self.capture_live() => DESIGN_WORKSPACE,
                            _ => target.label(),
                        };
                        let w = c.measure(label, 12.0, 500, 0.0);
                        let color = hex(if chosen { "#F2F4F8" } else { "#C9CFD8" });
                        c.text(&format!("target.{i}.label"), label, rect[0] + (170.0 - w) * 0.5, rect[1] + 71.5, 12.0, 500, 0.0, color);
                        self.card.hits.push(Target::CaptureTarget(i), rect);
                    }
                }
                Section::Options => {
                    let group = [x0 + 16.0, top, 348.0, 134.0];
                    c.plate("options.group", group, 14.0, hex("#1D2128"));
                    // `border-bottom: 1px solid rgba(255,255,255,.05)` under the first two rows.
                    for (i, y) in [top + 44.0, top + 89.0].into_iter().enumerate() {
                        c.plate(&format!("options.divider.{i}"), [x0 + 16.0, y, 348.0, 1.0], 0.0, over("#FFFFFF", 0.05, "#1D2128"));
                    }
                    let (bh, _) = spatil_hud::text::css_box(&c.font, 12.5, 400);
                    let label_top = |row: f32| row + (44.0 - bh) * 0.5;
                    c.text("delay.label", "Delay", x0 + 28.0, label_top(top), 12.5, 400, 0.0, hex("#F2F4F8"));
                    let hover = self.hovering(&Target::CaptureDelay);
                    let rect = widgets::dropdown(c, "delay.dropdown", x0 + 352.0, top + 8.0, 28.0, 8.0, "#2B3037", DELAYS[cap.delay], 12.0, (10.0, 6.0, 8.0), ("chevron-down", 11.0), hover);
                    self.card.hits.push(Target::CaptureDelay, rect);
                    c.text("cursor.label", "Show the cursor", x0 + 28.0, label_top(top + 45.0), 12.5, 400, 0.0, hex("#F2F4F8"));
                    self.switch_at(c, "cursor.switch", "capture-cursor", [x0 + 316.0, top + 57.0, 36.0, 20.0], cap.cursor, Target::CaptureCursor);
                    c.text("clipboard.label", "Also copy to clipboard", x0 + 28.0, label_top(top + 90.0), 12.5, 400, 0.0, hex("#F2F4F8"));
                    self.switch_at(c, "clipboard.switch", "capture-clipboard", [x0 + 316.0, top + 102.0, 36.0, 20.0], cap.clipboard, Target::CaptureClipboard);
                }
                Section::Primary => {
                    let rect = [x0 + 16.0, top, 348.0, 42.0];
                    let primary = if self.capture_live() { leads_to(cap.target).0 } else { cap.kind.primary() };
                    widgets::button(c, "primary", rect, 12.0, widgets::Style::Primary, primary, 13.0, 600, false);
                    self.card.hits.push(Target::CapturePrimary, rect);
                    c.paragraph("hint", self.capture_hint(), x0 + 16.0, top + 48.0, 348.0, 11.0, 400, 15.0, hex("#9AA3AF"), Align::Center);
                }
                Section::Foot => self.draw_foot(c, x0, top, corner, &date, false),
            }
        }
        if let Some(at) = self.card.capture_at.filter(|_| self.panel_has_keys())
            && let Some([x, y, w, h]) = self.card_target_rect(&STOPS[at])
        {
            // Round what is there, not on it: one of the four may have a ring of its own.
            const OFF: f32 = 4.0;
            let (rect, accent) = ([x - OFF, y - OFF, w + 2.0 * OFF, h + 2.0 * OFF], self.params.accent_color);
            let radius = if at < DELAY || at == PRIMARY { 14.0 } else { 10.0 } + OFF;
            c.panel("keys.ring", "outline", PanelInstance::outline(rect, radius, 2.0, with_canvas_alpha(c, accent)), Some(accent));
        }
    }

    /// Each target's little picture, in its 70x46 (or 80x46) box centred above the label.
    fn draw_capture_art(&mut self, c: &mut Canvas, i: usize, target: CaptureTarget, card: [f32; 4]) {
        let top = card[1] + 15.5;
        match target {
            CaptureTarget::Window => {
                let (bx, by) = (card[0] + 50.0, top);
                let m = M4::translate(bx as f64, by as f64, 0.0)
                    .mul(&css3d::perspective(160.0, [35.0, 23.0]))
                    .mul(&css3d::element([9.0, 6.0], M4::rotate_y(-22.0), [26.0, 17.0]));
                self.projected(c, &format!("target.{i}.art"), &m, 52.0, 34.0, |r| PanelInstance::fill(r, 3.0, hex("#3A404A")), Some(hex("#3A404A")));
                self.projected(c, &format!("target.{i}.art.inset"), &m, 52.0, 34.0, |r| PanelInstance::inset(r, 3.0, 0.0, 6.0, 0.0, hex("#4A515C")), None);
            }
            CaptureTarget::Area => {
                let (bx, by) = (card[0] + 50.0, top);
                let dashed = PanelInstance::border([bx + 8.0, by + 4.0, 54.0, 38.0], 3.0, 1.5, 15, Some((3.0, 1.5)), with_canvas_alpha(c, hex("#9AA3AF")));
                c.panel(&format!("target.{i}.art"), "border", dashed, None);
                let mark = |c: &mut Canvas, id: &str, rect: [f32; 4], sides: u8| {
                    let p = PanelInstance::border(rect, 0.0, 2.0, sides, None, with_canvas_alpha(c, hex("#F2F4F8")));
                    c.panel(id, "border", p, None);
                };
                mark(c, &format!("target.{i}.corner.0"), [bx + 4.0, by, 12.0, 12.0], 1 | 8);
                mark(c, &format!("target.{i}.corner.1"), [bx + 54.0, by + 34.0, 12.0, 12.0], 2 | 4);
            }
            CaptureTarget::Workspace => {
                let (bx, by) = (card[0] + 45.0, top);
                let p = M4::translate(bx as f64, by as f64, 0.0).mul(&css3d::perspective(160.0, [40.0, 23.0]));
                let side = |x: f64, deg: f64| p.mul(&css3d::element([x, 9.0], M4::rotate_y(deg), [12.0, 14.0]));
                self.projected(c, &format!("target.{i}.art.0"), &side(0.0, 32.0), 24.0, 28.0, |r| PanelInstance::fill(r, 2.0, hex("#30363F")), Some(hex("#30363F")));
                c.plate(&format!("target.{i}.art.1"), [bx + 27.0, by + 7.0, 26.0, 32.0], 2.0, hex("#3A404A"));
                self.projected(c, &format!("target.{i}.art.2"), &side(56.0, -32.0), 24.0, 28.0, |r| PanelInstance::fill(r, 2.0, hex("#30363F")), Some(hex("#30363F")));
            }
            CaptureTarget::View => {
                let (bx, by) = (card[0] + 50.0, top);
                let screen = [bx, by, 70.0, 46.0];
                c.plate(&format!("target.{i}.art"), screen, 4.0, hex("#0F1216"));
                let ring = PanelInstance::outline(screen, 4.0, 1.5, with_canvas_alpha(c, hex("#9AA3AF")));
                c.panel(&format!("target.{i}.art.ring"), "outline", ring, Some(hex("#9AA3AF")));
                let m = M4::translate(bx as f64, by as f64, 0.0)
                    .mul(&css3d::perspective(80.0, [35.0, 23.0]))
                    .mul(&css3d::element([-20.0, 24.0], M4::rotate_x(60.0), [55.0, 26.0]));
                let mut line = hex("#F2F4F8");
                line[3] = 0.45;
                self.projected(
                    c,
                    &format!("target.{i}.floor"),
                    &m,
                    110.0,
                    26.0,
                    |r| PanelInstance::grid(r, 0.0, 6.0, 1.0, line).over(hex("#0F1216")).clipped(screen, 4.0),
                    None,
                );
                c.plate(&format!("target.{i}.window"), [bx + 25.0, by + 8.0, 20.0, 13.0], 1.0, hex("#3A404A"));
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
        if let Some(at) = STOPS.iter().position(|stop| *stop == target).filter(|_| self.card.capture_at.is_some()) {
            self.card.capture_at = Some(at);
        }
        match target {
            Target::CaptureKind(i) => {
                self.capture.kind = if i == 0 { CaptureKind::Screenshot } else { CaptureKind::Recording };
            }
            Target::CaptureTarget(i) => {
                if let Some(t) = CaptureTarget::ALL.get(i) {
                    self.capture.target = *t;
                    self.capture_set();
                }
            }
            Target::CaptureDelay => {
                if let Some(anchor) = self.card_target_rect(&Target::CaptureDelay) {
                    self.open_choice("capture-delay", &DELAYS, self.capture.delay, anchor);
                }
            }
            Target::CaptureCursor => {
                self.capture.cursor = !self.capture.cursor;
                self.capture_set();
            }
            Target::CaptureClipboard => {
                self.capture.clipboard = !self.capture.clipboard;
                self.capture_set();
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

    /// As it was left; what nobody could have chosen stays as it is.
    pub fn set_capture(&mut self, target: &str, delay_s: u32, cursor: bool, clipboard: bool) {
        if let Some(target) = CaptureTarget::ALL.into_iter().find(|t| t.key() == target) {
            self.capture.target = target;
        }
        self.capture.delay = DELAYS_S.iter().position(|s| *s == delay_s).unwrap_or(0);
        (self.capture.cursor, self.capture.clipboard) = (cursor, clipboard);
    }

    /// A dropdown's choice from the HUD menu.
    pub fn choice_made(&mut self, name: &str, index: usize) {
        match name {
            "capture-delay" if index < DELAYS.len() => {
                crate::sample::log(&format!("capture delay {}", DELAYS[index]));
                self.capture.delay = index;
                self.capture_set();
            }
            other => tracing::debug!("no dropdown called {other}"),
        }
    }
}

#[cfg(test)]
#[path = "../tests/panels/capture.rs"]
mod tests;
