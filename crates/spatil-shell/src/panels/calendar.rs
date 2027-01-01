//! The Calendar destination.

use spatil_config::Corner;
use spatil_hud::canvas::Canvas;
use spatil_hud::tone::{Tone, paint};
use spatil_hud::widgets::{self, Style};

use crate::card::{Panel, Target};
use crate::sample::{CalendarEvent, Source};
use crate::panels::{self, HeadEnd};
use crate::Shell;
use crate::system::{Date, Request};

const GAP: f32 = 10.0;
const CELL_H: f32 = 34.0;
const WEEKDAYS: [&str; 7] = ["Mo", "Tu", "We", "Th", "Fr", "Sa", "Su"];
/// The list's text edge: the time column.
const LIST_TEXT: f32 = 28.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Section {
    Head,
    Month,
    Grid,
    Events,
    Empty,
    Foot,
}

impl Shell {
    fn calendar_today(&self) -> Date {
        match self.panel_source(Panel::Calendar) {
            Source::Demo => self.demo.today,
            _ => self.system.calendar.today,
        }
    }

    /// The month on show; it opens on today's.
    pub fn calendar_month(&self) -> (i32, u32) {
        let today = self.calendar_today();
        self.card.calendar.unwrap_or((today.0, today.1))
    }

    fn calendar_events(&self) -> Vec<CalendarEvent> {
        match self.panel_source(Panel::Calendar) {
            Source::Demo => self.demo.upcoming().into_iter().cloned().collect(),
            Source::Live => self.system.calendar.events.clone(),
            Source::Absent => Vec::new(),
        }
    }

    fn calendar_has_events_on(&self, date: Date) -> bool {
        match self.panel_source(Panel::Calendar) {
            Source::Demo => self.demo.has_events_on(date),
            Source::Live => self.system.calendar.marked.contains(&date),
            Source::Absent => false,
        }
    }

    fn calendar_sections(&self) -> Vec<(Section, f32)> {
        let (y, m) = self.calendar_month();
        let weeks = widgets::month_cells(y, m).len() / 7;
        let events = self.calendar_events();
        let list: f32 = events.iter().enumerate().map(|(i, _)| if i == 0 { 50.0 } else { 44.0 }).sum::<f32>()
            + 4.0 * events.len().saturating_sub(1) as f32;
        let mut s = vec![(Section::Head, 40.0), (Section::Month, 30.0), (Section::Grid, 22.0 + CELL_H * weeks as f32)];
        if events.is_empty() {
            s.push((Section::Empty, widgets::EMPTY_ROW));
        } else {
            s.push((Section::Events, list));
        }
        s.push((Section::Foot, 56.0));
        s
    }

    pub fn calendar_height(&self) -> f32 {
        panels::height(&self.calendar_sections().iter().map(|(_, h)| *h).collect::<Vec<_>>(), GAP)
    }

    pub fn draw_calendar(&mut self, c: &mut Canvas, card: [f32; 4], corner: Corner) {
        let x0 = card[0];
        let date = self.control_data().date;
        let (year, month) = self.calendar_month();
        for (section, top, _) in panels::place(corner, card, &self.calendar_sections(), Section::Foot, GAP) {
            match section {
                Section::Head => self.panel_head(c, x0, top, "Calendar", HeadEnd::None),
                Section::Month => {
                    let title = format!("{} {year}", widgets::MONTHS[(month - 1) as usize]);
                    c.text("month.title", &title, x0 + 18.0, top + 6.0, 13.0, 500, 0.0, Tone::Text.rgba());
                    for (id, icon, x, target) in [
                        ("month.prev", "chevron-left", x0 + 298.0, Target::MonthPrev),
                        ("month.next", "chevron-right", x0 + 332.0, Target::MonthNext),
                    ] {
                        let rect = [x, top, 30.0, 30.0];
                        let hover = self.hovering(&target);
                        widgets::button(c, id, rect, 9.0, Style::Icon(Some(Tone::Plate)), "", 0.0, 0, hover);
                        c.icon(&format!("{id}.icon"), icon, x + 8.0, top + 8.0);
                        self.card.hits.push(target, rect);
                    }
                }
                Section::Grid => self.draw_month(c, x0, top, year, month),
                Section::Events => {
                    let mut y = top;
                    for (i, ev) in self.calendar_events().iter().enumerate() {
                        let h = if i == 0 { 50.0 } else { 44.0 };
                        self.draw_event(c, i, x0, y, h, ev);
                        y += h + 4.0;
                    }
                }
                Section::Empty => widgets::empty_line(c, "empty", x0 + LIST_TEXT, top, "No upcoming events"),
                Section::Foot => self.draw_foot(c, x0, top, corner, &date, false),
            }
        }
    }

    fn draw_month(&mut self, c: &mut Canvas, x0: f32, top: f32, year: i32, month: u32) {
        let col = 348.0 / 7.0;
        for (i, wd) in WEEKDAYS.iter().enumerate() {
            let w = c.measure(wd, 11.0, 500, 0.0);
            let cx = x0 + 16.0 + col * i as f32;
            c.text(&format!("weekday.{i}"), wd, cx + (col - w) * 0.5, top + 2.5, 11.0, 500, 0.0, Tone::Quiet.rgba());
        }
        let today = self.calendar_today();
        for (n, day) in widgets::month_cells(year, month).into_iter().enumerate() {
            let (r, k) = (n / 7, n % 7);
            let cell = [x0 + 16.0 + col * k as f32, top + 22.0 + CELL_H * r as f32, col, CELL_H];
            let label = day.day.to_string();
            let is_today = day.in_month && (day.year, day.month, day.day) == today;
            let dot = self.calendar_has_events_on((day.year, day.month, day.day));
            let cx = cell[0] + col * 0.5;
            let id = format!("day.{r}.{k}");
            if is_today {
                let content = 28.0 + if dot { 5.0 } else { 0.0 };
                let ct = cell[1] + (CELL_H - content) * 0.5;
                c.plate(&format!("{id}.today"), [cx - 14.0, ct, 28.0, 28.0], 14.0, Tone::Text.rgba());
                let w = c.measure(&label, 12.5, 600, 0.0);
                c.text(&id, &label, cx - w * 0.5, ct + 5.5, 12.5, 600, 0.0, Tone::DarkInk.rgba());
                if dot {
                    c.plate(&format!("{id}.dot"), [cx - 2.0, ct + 29.0, 4.0, 4.0], 2.0, Tone::Quiet.rgba());
                }
            } else {
                let content = 20.0 + if dot { 5.0 } else { 0.0 };
                let ct = cell[1] + (CELL_H - content) * 0.5;
                let w = c.measure(&label, 12.5, 400, 0.0);
                let color = paint(if day.in_month { Tone::Text } else { Tone::OtherDay });
                let off = spatil_hud::text::line_box_offset(&c.font, 12.5, 400, 20.0);
                c.text(&id, &label, cx - w * 0.5, ct + off, 12.5, 400, 0.0, color);
                if dot {
                    c.plate(&format!("{id}.dot"), [cx - 2.0, ct + 21.0, 4.0, 4.0], 2.0, Tone::Quiet.rgba());
                }
            }
        }
    }

    fn draw_event(&mut self, c: &mut Canvas, i: usize, x0: f32, top: f32, h: f32, ev: &CalendarEvent) {
        let id = format!("event.{i}");
        if i == 0 {
            c.plate(&format!("{id}.plate"), [x0 + 16.0, top, 348.0, h], 12.0, Tone::Plate.rgba());
        }
        let lh = 14.95;
        let off = spatil_hud::text::line_box_offset(&c.font, 11.5, 400, lh);
        match (&ev.day_label, &ev.end) {
            (Some(day), _) => {
                let t = top + (h - lh) * 0.5;
                c.text(&format!("{id}.start"), day, x0 + 28.0, t + off, 11.5, 400, 0.0, Tone::Quiet.rgba());
            }
            (None, Some(end)) => {
                let t = top + (h - lh * 2.0) * 0.5;
                c.text(&format!("{id}.start"), &ev.start, x0 + 28.0, t + off, 11.5, 500, 0.0, Tone::Text.rgba());
                c.text(&format!("{id}.end"), end, x0 + 28.0, t + lh + off, 11.5, 400, 0.0, Tone::Quiet.rgba());
            }
            (None, None) => {
                let t = top + (h - lh) * 0.5;
                c.text(&format!("{id}.start"), &ev.start, x0 + 28.0, t + off, 11.5, 500, 0.0, Tone::Text.rgba());
            }
        }
        let weight = if i == 0 { 500 } else { 400 };
        let join_w = c.measure("Join", 12.0, 500, 0.0) + 24.0;
        // Text stops 12px short of Join, or at the row's right padding.
        let text_w = if ev.join { 352.0 - join_w - 12.0 - 82.0 } else { 352.0 - 82.0 };
        let title = spatil_hud::text::fit(&ev.title, &c.font, 13.0, weight, text_w).0;
        match &ev.detail {
            Some(detail) => {
                let t = top + (h - 33.0) * 0.5;
                let detail = spatil_hud::text::fit(detail, &c.font, 11.5, 400, text_w).0;
                c.text(&format!("{id}.title"), &title, x0 + 82.0, t, 13.0, weight, 0.0, Tone::Text.rgba());
                c.text(&format!("{id}.detail"), &detail, x0 + 82.0, t + 18.0, 11.5, 400, 0.0, Tone::Quiet.rgba());
            }
            None => {
                c.text(&format!("{id}.title"), &title, x0 + 82.0, top + (h - 18.0) * 0.5, 13.0, weight, 0.0, Tone::Text.rgba());
            }
        }
        if ev.join {
            let rect = [x0 + 352.0 - join_w, top + (h - 30.0) * 0.5, join_w, 30.0];
            let hover = self.hovering(&Target::EventJoin(i));
            widgets::button(c, &format!("{id}.join"), rect, 9.0, Style::Icon(Some(Tone::Key)), "Join", 12.0, 500, hover);
            self.card.hits.push(Target::EventJoin(i), rect);
        }
    }

    pub fn calendar_activate(&mut self, target: Target) {
        let (y, m) = self.calendar_month();
        match target {
            Target::MonthPrev => self.card.calendar = Some(widgets::add_months(y, m, -1)),
            Target::MonthNext => self.card.calendar = Some(widgets::add_months(y, m, 1)),
            Target::EventJoin(i) => {
                if let Some(ev) = self.calendar_events().get(i) {
                    match &ev.link {
                        Some(link) => self.ask(Request::OpenLink(link.clone())),
                        None => self.would(&format!("join {}", ev.title), &format!("join {}", ev.title)),
                    }
                }
            }
            _ => {}
        }
    }
}
