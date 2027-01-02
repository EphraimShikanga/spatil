//! The Calendar destination.

use spatil_config::Corner;
use spatil_hud::canvas::Canvas;
use spatil_hud::render::panel::PanelInstance;
use spatil_hud::tone::{Tone, paint};
use spatil_hud::widgets::{self, Style};
use spatil_hud::size::{corner, height, pad, text, width};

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

fn spoken((year, month, day): Date) -> String {
    let name = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"][widgets::weekday(year, month, day) as usize % 7];
    format!("{name} {day} {}", widgets::MONTHS[(month - 1) as usize])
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

    /// What is listed: the picked day's events, or what comes next.
    fn calendar_events(&self) -> Vec<CalendarEvent> {
        let Some(day) = self.card.calendar_day else { return self.calendar_upcoming() };
        match self.panel_source(Panel::Calendar) {
            Source::Demo => self.demo.on_day(day),
            Source::Live => self.system.calendar.picked.as_ref().filter(|(date, _)| *date == day).map(|(_, events)| events.clone()).unwrap_or_default(),
            Source::Absent => Vec::new(),
        }
    }

    fn calendar_upcoming(&self) -> Vec<CalendarEvent> {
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
        let tall = |n: usize| if n == 0 { widgets::EMPTY_ROW } else { 50.0 + 48.0 * (n - 1) as f32 };
        let events = self.calendar_events();
        // Going from day to day only ever makes the panel longer than it was, never shorter.
        let list = tall(events.len()).max(tall(self.calendar_upcoming().len()));
        let mut s = vec![(Section::Head, 40.0), (Section::Month, 30.0), (Section::Grid, 22.0 + CELL_H * weeks as f32)];
        if events.is_empty() {
            s.push((Section::Empty, list));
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
                    c.text("month.title", &title, x0 + pad::LABEL, top + 6.0, text::NORMAL, 500, 0.0, Tone::Text.rgba());
                    for (id, icon, x, target) in [
                        ("month.prev", "chevron-left", x0 + 298.0, Target::MonthPrev),
                        ("month.next", "chevron-right", x0 + 332.0, Target::MonthNext),
                    ] {
                        let rect = [x, top, 30.0, 30.0];
                        let hover = self.hovering(&target);
                        widgets::button(c, id, rect, corner::BUTTON, Style::Icon(Some(Tone::Plate)), "", 0.0, 0, hover);
                        c.icon(&format!("{id}.icon"), icon, x + 8.0, top + 8.0);
                        self.card.hits.push(target, rect);
                        self.card.hits.round(rect, corner::BUTTON);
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
                Section::Empty => {
                    let line = match self.card.calendar_day {
                        Some(day) => format!("Nothing on {}", spoken(day)),
                        None => "No upcoming events".into(),
                    };
                    widgets::empty_line(c, "empty", x0 + LIST_TEXT, top, &line);
                }
                Section::Foot => self.draw_foot(c, x0, top, corner, &date, false),
            }
        }
    }

    fn draw_month(&mut self, c: &mut Canvas, x0: f32, top: f32, year: i32, month: u32) {
        let col = width::PLATE / 7.0;
        for (i, wd) in WEEKDAYS.iter().enumerate() {
            let w = c.measure(wd, text::LABEL, 500, 0.0);
            let cx = x0 + pad::CARD + col * i as f32;
            c.text(&format!("weekday.{i}"), wd, cx + (col - w) * 0.5, top + 2.5, text::LABEL, 500, 0.0, Tone::Quiet.rgba());
        }
        let today = self.calendar_today();
        for (n, day) in widgets::month_cells(year, month).into_iter().enumerate() {
            let (r, k) = (n / 7, n % 7);
            let cell = [x0 + pad::CARD + col * k as f32, top + 22.0 + CELL_H * r as f32, col, CELL_H];
            let label = day.day.to_string();
            let date = (day.year, day.month, day.day);
            let is_today = day.in_month && date == today;
            let dot = self.calendar_has_events_on(date);
            let cx = cell[0] + col * 0.5;
            let id = format!("day.{r}.{k}");
            self.card.hits.push(Target::CalendarDay(date), cell);
            // The circle today has, with the dot under it.
            self.card.hits.round([cx - 18.0, cell[1] - 1.0, 36.0, 36.0], 18.0);
            if self.card.calendar_day == Some(date) {
                let middle = cell[1] + CELL_H * 0.5 - if dot { 2.5 } else { 0.0 };
                let ink = Tone::Text.rgba();
                let (round, thick) = if is_today { ([cx - 16.0, middle - 16.0, 32.0, 32.0], 1.0) } else { ([cx - 14.0, middle - 14.0, 28.0, 28.0], 1.5) };
                c.panel(&format!("{id}.picked"), "outline", PanelInstance::outline(round, round[2] * 0.5, thick, widgets::with_canvas_alpha(c, ink)), Some(ink));
            } else if self.hovering(&Target::CalendarDay(date)) && !is_today {
                let middle = cell[1] + CELL_H * 0.5 - if dot { 2.5 } else { 0.0 };
                c.plate(&format!("{id}.hover"), [cx - 14.0, middle - 14.0, 28.0, 28.0], 14.0, Tone::Plate);
            }
            if is_today {
                let content = 28.0 + if dot { 5.0 } else { 0.0 };
                let ct = cell[1] + (CELL_H - content) * 0.5;
                c.plate(&format!("{id}.today"), [cx - 14.0, ct, 28.0, 28.0], 14.0, Tone::Text);
                let w = c.measure(&label, text::ROW, 600, 0.0);
                c.text(&id, &label, cx - w * 0.5, ct + 5.5, text::ROW, 600, 0.0, Tone::DarkInk.rgba());
                if dot {
                    c.plate(&format!("{id}.dot"), [cx - 2.0, ct + 29.0, 4.0, 4.0], 2.0, Tone::Quiet);
                }
            } else {
                let content = 20.0 + if dot { 5.0 } else { 0.0 };
                let ct = cell[1] + (CELL_H - content) * 0.5;
                let w = c.measure(&label, text::ROW, 400, 0.0);
                let color = paint(if day.in_month { Tone::Text } else { Tone::OtherDay });
                let off = spatil_hud::text::line_box_offset(&c.font, 12.5, 400, 20.0);
                c.text(&id, &label, cx - w * 0.5, ct + off, text::ROW, 400, 0.0, color);
                if dot {
                    c.plate(&format!("{id}.dot"), [cx - 2.0, ct + 21.0, 4.0, 4.0], 2.0, Tone::Quiet);
                }
            }
        }
    }

    fn draw_event(&mut self, c: &mut Canvas, i: usize, x0: f32, top: f32, h: f32, ev: &CalendarEvent) {
        let id = format!("event.{i}");
        if i == 0 {
            c.plate(&format!("{id}.plate"), [x0 + pad::CARD, top, width::PLATE, h], corner::ROW, Tone::Plate);
        }
        let lh = 14.95;
        let off = spatil_hud::text::line_box_offset(&c.font, 11.5, 400, lh);
        match (&ev.day_label, &ev.end) {
            (Some(day), _) => {
                let t = top + (h - lh) * 0.5;
                c.text(&format!("{id}.start"), day, x0 + 28.0, t + off, text::DETAIL, 400, 0.0, Tone::Quiet.rgba());
            }
            (None, Some(end)) => {
                let t = top + (h - lh * 2.0) * 0.5;
                c.text(&format!("{id}.start"), &ev.start, x0 + 28.0, t + off, text::DETAIL, 500, 0.0, Tone::Text.rgba());
                c.text(&format!("{id}.end"), end, x0 + 28.0, t + lh + off, text::DETAIL, 400, 0.0, Tone::Quiet.rgba());
            }
            (None, None) => {
                let t = top + (h - lh) * 0.5;
                c.text(&format!("{id}.start"), &ev.start, x0 + 28.0, t + off, text::DETAIL, 500, 0.0, Tone::Text.rgba());
            }
        }
        let weight = if i == 0 { 500 } else { 400 };
        let join_w = c.measure("Join", text::SMALL, 500, 0.0) + 24.0;
        // Text stops 12px short of Join, or at the row's right padding.
        let text_w = if ev.join { 352.0 - join_w - 12.0 - 82.0 } else { 352.0 - 82.0 };
        let title = spatil_hud::text::fit(&ev.title, &c.font, text::NORMAL, weight, text_w).0;
        match &ev.detail {
            Some(detail) => {
                let t = top + (h - 33.0) * 0.5;
                let detail = spatil_hud::text::fit(detail, &c.font, text::DETAIL, 400, text_w).0;
                c.text(&format!("{id}.title"), &title, x0 + 82.0, t, text::NORMAL, weight, 0.0, Tone::Text.rgba());
                c.text(&format!("{id}.detail"), &detail, x0 + 82.0, t + 18.0, text::DETAIL, 400, 0.0, Tone::Quiet.rgba());
            }
            None => {
                c.text(&format!("{id}.title"), &title, x0 + 82.0, top + (h - 18.0) * 0.5, text::NORMAL, weight, 0.0, Tone::Text.rgba());
            }
        }
        if ev.join {
            let rect = [x0 + 352.0 - join_w, top + (h - height::BUTTON) * 0.5, join_w, height::BUTTON];
            let hover = self.hovering(&Target::EventJoin(i));
            widgets::button(c, &format!("{id}.join"), rect, corner::BUTTON, Style::Icon(Some(Tone::Key)), "Join", text::SMALL, 500, hover);
            self.card.hits.push(Target::EventJoin(i), rect);
            self.card.hits.round(rect, corner::BUTTON);
        }
    }

    /// The day the keys come to: the one they are on, the picked one, or today.
    pub(crate) fn calendar_day_at(&self) -> Date {
        let (year, month) = self.calendar_month();
        let on = match self.keys_at() {
            Some(Target::CalendarDay(day)) => Some(*day),
            _ => self.card.calendar_day,
        };
        on.or(Some(self.calendar_today()).filter(|day| (day.0, day.1) == (year, month))).unwrap_or((year, month, 1))
    }

    /// The day before `day` or after it, if the month on show has it.
    pub(crate) fn day_beside(&self, day: Date, way: i32) -> Option<Date> {
        let (year, month) = self.calendar_month();
        let days: Vec<Date> = widgets::month_cells(year, month).into_iter().map(|d| (d.year, d.month, d.day)).collect();
        let at = days.iter().position(|d| *d == day)?;
        days.get(at.checked_add_signed(way as isize)?).copied()
    }

    pub fn calendar_activate(&mut self, target: Target) {
        let (y, m) = self.calendar_month();
        match target {
            Target::MonthPrev | Target::MonthNext => {
                let way = if target == Target::MonthPrev { -1 } else { 1 };
                (self.card.calendar, self.card.calendar_day) = (Some(widgets::add_months(y, m, way)), None);
            }
            // Once more, and what comes next is back.
            Target::CalendarDay(day) => self.card.calendar_day = (self.card.calendar_day != Some(day)).then_some(day),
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
