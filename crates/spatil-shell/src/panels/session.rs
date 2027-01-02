//! The Power panel: Lock, Sleep, and rows that confirm inline.

use spatil_config::Corner;
use spatil_hud::canvas::{Align, Canvas};
use spatil_hud::icons::Swap;
use spatil_hud::tone::{Tone, paint};
use spatil_hud::widgets::{self, Style};
use spatil_hud::size::{corner, gap, height, pad, text, width};

use crate::card::{Panel, Target};
use crate::sample::{SessionAction, Source};
use crate::panels::{self, HeadEnd};
use crate::Shell;
use crate::system::{Request, SessionCommand, gated};

const GAP: f32 = 12.0;
const ROW: f32 = height::TALL_ROW;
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
fn glyph(action: SessionAction, open: bool) -> (&'static str, Vec<Swap>) {
    let name = action.icon();
    match (action, open) {
        (SessionAction::ShutDown, true) => (name, vec![]),
        (SessionAction::ShutDown, false) => (name, vec![Swap::Ink(Tone::Text, Tone::Soft), Swap::Line("stroke-width=\"2\"", "stroke-width=\"1.9\"")]),
        (_, false) => (name, vec![]),
        (_, true) => (name, vec![Swap::Ink(Tone::Soft, Tone::Text), Swap::Line("stroke-width=\"1.9\"", "stroke-width=\"2\"")]),
    }
}

impl Shell {
    fn session_demo(&self) -> bool {
        self.panel_source(Panel::Session) == Source::Demo
    }

    /// The design's copy under the fixture; live, only the running-command sentence (the
    /// world-saved sentence waits for saved layouts).
    fn session_body(&self) -> Option<String> {
        if self.session_demo() { Some(BODY.to_string()) } else { self.system.session.running.clone() }
    }

    fn session_enabled(&self, command: SessionCommand) -> bool {
        self.session_demo() || gated(self.system.session.gates.as_ref(), command)
    }

    fn session_body_lines(&self) -> usize {
        let Some(body) = self.session_body() else { return 0 };
        let font = self.theme.font.clone();
        spatil_hud::canvas::layout_flow(&[spatil_hud::canvas::Run::text(&body, 400, [1.0; 4])], &font, text::DETAIL, 282.0)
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
                        let rect = [x0 + pad::CARD + 178.0 * i as f32, top, 170.0, 64.0];
                        let enabled = self.session_enabled(command);
                        let hover = enabled && self.hovering(&target);
                        let (title_color, detail_color) = if enabled { (Tone::Text, Tone::Quiet) } else { (widgets::TEXT_3, widgets::TEXT_3) };
                        c.plate(&format!("big.{i}"), rect, corner::PLATE, widgets::fill(Tone::Plate, hover));
                        if enabled {
                            c.icon(&format!("big.{i}.icon"), icon, rect[0] + 14.0, top + 22.5);
                            self.card.hits.push(target, rect);
                            self.card.hits.round(rect, corner::PLATE);
                        } else {
                            widgets::disabled_icon(c, &format!("big.{i}.icon"), icon, rect[0] + 14.0, top + 22.5);
                        }
                        c.text(&format!("big.{i}.title"), title, rect[0] + 45.0, top + 15.5, text::NORMAL, 500, 0.0, paint(title_color));
                        c.text(&format!("big.{i}.detail"), detail, rect[0] + 45.0, top + 33.5, text::DETAIL, 400, 0.0, paint(detail_color));
                    }
                }
                Section::Rows => {
                    widgets::bed(c, "rows.group", x0, top, h);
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
                        let row = [x0 + pad::CARD, y, width::PLATE, ROW];
                        let (icon, recolor) = glyph(action, false);
                        if self.session_enabled(SessionCommand::Row(action)) {
                            self.row_area(c, &format!("row.{id}"), Target::SessionRow(action), row, false);
                            c.icon_with(&format!("row.{id}.icon"), icon, x0 + 30.0, y + 13.0, &recolor);
                            c.text(&format!("row.{id}.label"), action.label(), x0 + 60.0, y + 13.0, text::NORMAL, 400, 0.0, Tone::Text.rgba());
                        } else {
                            c.hit(&format!("row.{id}"), row);
                            widgets::disabled_icon(c, &format!("row.{id}.icon"), icon, x0 + 30.0, y + 13.0);
                            c.text(&format!("row.{id}.label"), action.label(), x0 + 60.0, y + 13.0, text::NORMAL, 400, 0.0, widgets::TEXT_3.rgba());
                        }
                        y += ROW;
                    }
                }
                Section::Foot => self.draw_foot(c, x0, top, corner, &date, false),
            }
        }
    }

    fn draw_confirm(&mut self, c: &mut Canvas, x0: f32, top: f32, h: f32, action: SessionAction) {
        c.plate("confirm.plate", [x0 + 22.0, top, 336.0, h], 11.0, Tone::Question);
        self.card.scroll.wants(Target::SessionRow(action), [x0 + 22.0, top, 336.0, h]);
        let (icon, recolor) = glyph(action, true);
        c.icon_with("confirm.icon", icon, x0 + 34.0, top + 12.0, &recolor);
        c.text("confirm.title", &format!("{}?", action.label()), x0 + 64.0, top + 12.0, text::NORMAL, 500, 0.0, Tone::Text.rgba());
        let lines = match self.session_body() {
            Some(body) => c.paragraph("confirm.body", &body, x0 + 64.0, top + 40.0, 282.0, text::DETAIL, 400, 16.675, Tone::Quiet.rgba(), Align::Left),
            None => 0,
        };
        let by = top + 40.0 + body_block(lines);
        let verb = action.label();
        let ok_w = c.measure(verb, text::SMALL, 600, 0.0) + 2.0 * pad::BUTTON;
        let cancel_w = c.measure("Cancel", text::SMALL, 500, 0.0) + 2.0 * pad::BUTTON;
        let ok = [x0 + 346.0 - ok_w, by, ok_w, height::ANSWER];
        let cancel = [ok[0] - gap::BUTTONS - cancel_w, by, cancel_w, height::ANSWER];
        let hover_cancel = self.hovering(&Target::SessionCancel);
        widgets::button(c, "confirm.cancel", cancel, corner::BUTTON, Style::Icon(Some(Tone::Raised)), "Cancel", text::SMALL, 500, hover_cancel);
        widgets::button(c, "confirm.ok", ok, corner::BUTTON, Style::Primary, verb, text::SMALL, 600, false);
        self.card.hits.push(Target::SessionCancel, cancel);
        self.card.hits.round(cancel, corner::BUTTON);
        self.card.hits.push(Target::SessionConfirm, ok);
        self.card.hits.round(ok, corner::BUTTON);
    }

    pub fn session_activate(&mut self, target: Target) {
        if !self.session_demo() {
            return self.session_activate_live(target);
        }
        match target {
            Target::SessionLock => self.would("lock", "lock the screen"),
            Target::SessionSleep => self.would("sleep", "sleep"),
            Target::SessionRow(action) => self.demo.confirm = Some(action),
            Target::SessionCancel => self.demo.confirm = None,
            Target::SessionConfirm => {
                if let Some(action) = self.demo.session_confirm() {
                    let does = action.label().to_lowercase();
                    self.would(&does, &does);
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
                    self.ask(Request::ReadRunning);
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
            self.ask(Request::Session(command));
        }
    }
}

#[cfg(test)]
#[path = "../tests/panels/session.rs"]
mod tests;
