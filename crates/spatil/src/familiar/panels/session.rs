//! The Power panel (`Session.dc.html`): Lock, Sleep, and rows that confirm inline.

use crate::renderer::orb::Corner;
use crate::hud::canvas::{Align, Canvas};
use crate::familiar::card::{Panel, Target};
use crate::familiar::sample::{SessionAction, Source};
use crate::familiar::panels::{self, HeadEnd};
use crate::familiar::session::{SessionCommand, gated};
use crate::hud::widgets::{self, Style, hex};
use crate::state::SpatilState;

const GAP: f32 = 12.0;
const ROW: f32 = 44.0;
pub const BODY: &str =
    "Your world is saved: every window's place, the view and your constellations come back next time. Kitty has a running command.";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Section {
    Head,
    Big,
    Rows,
    Foot,
}

/// The confirmation block: padding 12, title 18, gap 10, the body's lines and gap 10 (when there
/// is a body), buttons 32.
pub fn confirm_height(body_lines: usize) -> f32 {
    12.0 + 18.0 + 10.0 + body_block(body_lines) + 32.0 + 12.0
}

fn body_block(lines: usize) -> f32 {
    if lines == 0 { 0.0 } else { 16.675 * lines as f32 + 10.0 }
}

/// A row's glyph as the closed row draws it, and as the confirmation's title draws it
/// (asked: the row's own glyph in the title's colour and weight; Shut down's the other way).
fn glyph(action: SessionAction, open: bool) -> (&'static str, Vec<(&'static str, &'static str)>) {
    let name = action.icon();
    match (action, open) {
        (SessionAction::ShutDown, true) => (name, vec![]),
        (SessionAction::ShutDown, false) => (name, vec![("#F2F4F8", "#C9CFD8"), ("stroke-width=\"2\"", "stroke-width=\"1.9\"")]),
        (_, false) => (name, vec![]),
        (_, true) => (name, vec![("#C9CFD8", "#F2F4F8"), ("stroke-width=\"1.9\"", "stroke-width=\"2\"")]),
    }
}

impl SpatilState {
    fn session_demo(&self) -> bool {
        self.panel_source(Panel::Session) == Source::Demo
    }

    /// The design's copy under the fixture; live, only the running-command sentence (the
    /// world-saved sentence waits for saved layouts).
    fn session_body(&self) -> Option<String> {
        if self.session_demo() { Some(BODY.to_string()) } else { self.logind.running.clone() }
    }

    fn session_enabled(&self, command: SessionCommand) -> bool {
        self.session_demo() || gated(self.logind.gates.as_ref(), command)
    }

    fn session_body_lines(&self) -> usize {
        let Some(body) = self.session_body() else { return 0 };
        let font = self.config.shell.font.clone();
        crate::hud::canvas::layout_flow(&[crate::hud::canvas::Run::text(&body, 400, [1.0; 4])], &font, 11.5, 282.0)
            .last()
            .map_or(1, |f| f.line + 1)
    }

    fn session_rows_height(&self) -> f32 {
        let rows = SessionAction::ROWS.len() as f32;
        match self.demo.confirm {
            Some(_) => 8.0 + ROW * (rows - 1.0) + 4.0 + confirm_height(self.session_body_lines()) + 2.0,
            None => 8.0 + ROW * rows,
        }
    }

    fn session_sections(&self) -> Vec<(Section, f32)> {
        vec![(Section::Head, 40.0), (Section::Big, 64.0), (Section::Rows, self.session_rows_height()), (Section::Foot, 56.0)]
    }

    pub fn session_height(&self) -> f32 {
        panels::height(&self.session_sections().iter().map(|(_, h)| *h).collect::<Vec<_>>(), GAP)
    }

    pub fn draw_session(&mut self, c: &mut Canvas, card: [f32; 4], corner: Corner) {
        let x0 = card[0];
        let date = self.control_data().date;
        for (section, top, h) in panels::place(corner, card, &self.session_sections(), Section::Foot, GAP) {
            match section {
                Section::Head => self.panel_head(c, x0, top, "Power", HeadEnd::None),
                Section::Big => {
                    for (i, (icon, title, detail, target, command)) in [
                        ("session-lock", "Lock", "Super L", Target::SessionLock, SessionCommand::Lock),
                        ("session-sleep", "Sleep", "Wakes as you left it", Target::SessionSleep, SessionCommand::Sleep),
                    ]
                    .into_iter()
                    .enumerate()
                    {
                        let rect = [x0 + 16.0 + 178.0 * i as f32, top, 170.0, 64.0];
                        let enabled = self.session_enabled(command);
                        let hover = enabled && self.hovering(&target);
                        let (title_color, detail_color) = if enabled { ("#F2F4F8", "#9AA3AF") } else { (widgets::TEXT_3, widgets::TEXT_3) };
                        c.plate(&format!("big.{i}"), rect, 14.0, widgets::fill("#1D2128", hover));
                        if enabled {
                            c.icon(&format!("big.{i}.icon"), icon, rect[0] + 14.0, top + 22.5);
                            self.card.hits.push(target, rect);
                        } else {
                            widgets::disabled_icon(c, &format!("big.{i}.icon"), icon, rect[0] + 14.0, top + 22.5);
                        }
                        c.text(&format!("big.{i}.title"), title, rect[0] + 45.0, top + 15.5, 13.0, 500, 0.0, hex(title_color));
                        c.text(&format!("big.{i}.detail"), detail, rect[0] + 45.0, top + 33.5, 11.5, 400, 0.0, hex(detail_color));
                    }
                }
                Section::Rows => {
                    c.plate("rows.group", [x0 + 16.0, top, 348.0, h], 14.0, hex("#1D2128"));
                    let mut y = top + 4.0;
                    for action in SessionAction::ROWS {
                        let id = match action {
                            SessionAction::LogOut => "logout",
                            SessionAction::Restart => "restart",
                            SessionAction::ShutDown => "shutdown",
                        };
                        if self.demo.confirm == Some(action) {
                            y += 4.0;
                            let block = confirm_height(self.session_body_lines());
                            self.draw_confirm(c, x0, y, block, action);
                            y += block + 2.0;
                            continue;
                        }
                        let row = [x0 + 16.0, y, 348.0, ROW];
                        let (icon, recolor) = glyph(action, false);
                        if self.session_enabled(SessionCommand::Row(action)) {
                            self.hit_area(c, &format!("row.{id}"), Target::SessionRow(action), row);
                            c.icon_with(&format!("row.{id}.icon"), icon, x0 + 30.0, y + 13.0, &recolor);
                            c.text(&format!("row.{id}.label"), action.label(), x0 + 60.0, y + 13.0, 13.0, 400, 0.0, hex("#F2F4F8"));
                        } else {
                            c.hit(&format!("row.{id}"), row);
                            widgets::disabled_icon(c, &format!("row.{id}.icon"), icon, x0 + 30.0, y + 13.0);
                            c.text(&format!("row.{id}.label"), action.label(), x0 + 60.0, y + 13.0, 13.0, 400, 0.0, hex(widgets::TEXT_3));
                        }
                        y += ROW;
                    }
                }
                Section::Foot => self.draw_foot(c, x0, top, corner, &date, false),
            }
        }
    }

    fn draw_confirm(&mut self, c: &mut Canvas, x0: f32, top: f32, h: f32, action: SessionAction) {
        c.plate("confirm.plate", [x0 + 22.0, top, 336.0, h], 11.0, hex("#252A32"));
        let (icon, recolor) = glyph(action, true);
        c.icon_with("confirm.icon", icon, x0 + 34.0, top + 12.0, &recolor);
        c.text("confirm.title", &format!("{}?", action.label()), x0 + 64.0, top + 12.0, 13.0, 500, 0.0, hex("#F2F4F8"));
        let lines = match self.session_body() {
            Some(body) => c.paragraph("confirm.body", &body, x0 + 64.0, top + 40.0, 282.0, 11.5, 400, 16.675, hex("#9AA3AF"), Align::Left),
            None => 0,
        };
        let by = top + 40.0 + body_block(lines);
        let verb = action.label();
        let ok_w = c.measure(verb, 12.0, 600, 0.0) + 28.0;
        let cancel_w = c.measure("Cancel", 12.0, 500, 0.0) + 28.0;
        let ok = [x0 + 346.0 - ok_w, by, ok_w, 32.0];
        let cancel = [ok[0] - 8.0 - cancel_w, by, cancel_w, 32.0];
        let hover_cancel = self.hovering(&Target::SessionCancel);
        widgets::button(c, "confirm.cancel", cancel, 9.0, Style::Icon(Some("#343A43")), "Cancel", 12.0, 500, hover_cancel);
        c.plate("confirm.ok", ok, 9.0, hex("#F2F4F8"));
        widgets::centred_text(c, "confirm.ok", verb, ok, 12.0, 600, hex("#0F1216"));
        self.card.hits.push(Target::SessionCancel, cancel);
        self.card.hits.push(Target::SessionConfirm, ok);
    }

    pub fn session_activate(&mut self, target: Target) {
        if !self.session_demo() {
            return self.session_activate_live(target);
        }
        match target {
            Target::SessionLock => crate::familiar::sample::log("lock"),
            Target::SessionSleep => crate::familiar::sample::log("sleep"),
            Target::SessionRow(action) => self.demo.confirm = Some(action),
            Target::SessionCancel => self.demo.confirm = None,
            Target::SessionConfirm => {
                if let Some(action) = self.demo.session_confirm() {
                    tracing::info!("demo: {}", action.label().to_lowercase());
                }
            }
            _ => {}
        }
    }

    fn session_activate_live(&mut self, target: Target) {
        let command = match target {
            Target::SessionLock => SessionCommand::Lock,
            Target::SessionSleep => SessionCommand::Sleep,
            Target::SessionRow(action) => {
                if self.session_enabled(SessionCommand::Row(action)) {
                    self.read_running_commands();
                    self.demo.confirm = Some(action);
                }
                return;
            }
            Target::SessionCancel => {
                self.demo.confirm = None;
                return;
            }
            Target::SessionConfirm => match self.demo.session_confirm() {
                Some(action) => SessionCommand::Row(action),
                None => return,
            },
            _ => return,
        };
        if self.session_enabled(command) {
            self.session_command(command);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_confirmation_is_as_tall_as_the_design() {
        assert!((confirm_height(3) - 144.02).abs() < 0.01, "Session.spec.json #27");
    }

    #[test]
    fn a_confirmation_without_a_body_drops_its_gap() {
        assert!((confirm_height(0) - 84.0).abs() < 0.01);
    }

    #[test]
    fn glyphs_follow_the_answers() {
        assert!(glyph(SessionAction::ShutDown, true).1.is_empty(), "the confirmation's own glyph");
        assert!(glyph(SessionAction::ShutDown, false).1.contains(&("#F2F4F8", "#C9CFD8")));
        assert!(glyph(SessionAction::LogOut, true).1.contains(&("#C9CFD8", "#F2F4F8")));
    }
}
