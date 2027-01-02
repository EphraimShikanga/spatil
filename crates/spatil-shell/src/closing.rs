//! Shutting down, restarting and logging out: the card that says who is awaited, and the orb going out at the end.

use spatil_hud::canvas::Canvas;
use spatil_hud::render::HudRenderer;
use spatil_hud::text;
use spatil_hud::tone::{Tone, paint};
use spatil_hud::widgets::{HitList, centred_text, focus_ring};
use spatil_hud::size::{self, corner, height, pad};

use crate::choosing::{INK, KEY, QUIET, surface};
use crate::flight::mix;
use crate::geom::Point;
use crate::password::{PasswordKey, check, line, telling_sign, warning_sign};
use crate::sample::SessionAction;
use crate::{Next, Shell};

const WIDTH: f32 = 480.0;
/// Between the card and the edges of a small screen.
const EDGE: f32 = pad::EDGE;
/// How far down the screen it is, as a share of its height: over the windows, not before them.
const DOWN: f32 = 0.05;
const PAD: f32 = pad::ASKS;
const HEAD: f32 = 78.0;
const TEXT_X: f32 = 72.0;
const CLOCK: [f32; 3] = [14.0, 18.0, 44.0];
const ROW_H: f32 = height::CARD_ROW;
const ROWS_PAD: f32 = 4.0;
const BUTTON_H: f32 = height::CARD_BUTTON;
const FOOT: f32 = BUTTON_H + 22.0;
const SIGN: f32 = 16.0;
const PLATE: Tone = Tone::Plate;
const DARK_INK: Tone = Tone::DarkInk;

const FADE_MS: f32 = 160.0;
/// How fast its bottom edge follows, per second.
const GLIDES: f32 = 16.0;
/// Enter does nothing for this long after the card comes or asks something else: it was meant for what was there before.
const NO_ENTER_MS: f64 = 1000.0;
/// A name on a button is no wider.
const NAME_ON_BUTTON: f32 = 110.0;

/// The end, in milliseconds: dark, and every mark out. A restart turns the hands first.
const GOES_OUT_MS: f32 = 900.0;
const TURNS_MS: f32 = 450.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppIs {
    /// Asked to close a moment ago.
    Asked,
    /// It was asked, and is still there.
    Stays,
    Frozen,
    Closed,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ClosingApp {
    pub name: String,
    pub is: AppIs,
}

/// How far it is, as the host knows it.
#[derive(Debug, Clone, PartialEq)]
pub struct Closing {
    pub how: SessionAction,
    pub apps: Vec<ClosingApp>,
    /// Who else holds it back, and why.
    pub holds: Vec<(String, String)>,
    /// A recording is being finished.
    pub saves: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClosingDid {
    Cancel,
    Anyway,
    Go,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Sign {
    Gone,
    Open,
    Warns,
}

#[derive(Debug, Clone, PartialEq)]
struct Row {
    sign: Sign,
    name: String,
    what: String,
}

/// Everything the card says.
#[derive(Debug, Clone, Default, PartialEq)]
struct Words {
    title: String,
    /// What of the title may be cut short.
    named: Option<String>,
    under: String,
    rows: Vec<Row>,
    /// From the left. The last is the first choice if it is `Go`.
    buttons: Vec<(ClosingDid, String)>,
}

#[derive(Default)]
pub struct ClosingRuntime {
    told: Option<Closing>,
    words: Words,
    open: bool,
    shown: f32,
    /// How tall everything under the head is, on its way to what it should be.
    rest: f32,
    at: Option<ClosingDid>,
    hovered: Option<ClosingDid>,
    pressed: Option<ClosingDid>,
    /// An app has the keys.
    lent: bool,
    asked_ms: f64,
    /// Milliseconds into the end.
    ends: Option<f32>,
    hits: HitList<ClosingDid>,
    card: [f32; 4],
}

/// Apps that say the same, with their number when there are several of a name.
fn rows(apps: &[&ClosingApp]) -> Vec<Row> {
    let mut groups: Vec<(&ClosingApp, usize)> = Vec::new();
    for app in apps {
        match groups.iter_mut().find(|(other, _)| other == app) {
            Some((_, count)) => *count += 1,
            None => groups.push((app, 1)),
        }
    }
    let row = |(app, count): (&ClosingApp, usize)| {
        let (sign, what) = match app.is {
            AppIs::Closed => (Sign::Gone, "Closed"),
            AppIs::Asked => (Sign::Open, "Still open"),
            AppIs::Stays => (Sign::Warns, "May have unsaved work"),
            AppIs::Frozen => (Sign::Warns, "Isn't responding"),
        };
        Row { sign, name: if count > 1 { format!("{} ({count})", app.name) } else { app.name.clone() }, what: what.into() }
    };
    groups.into_iter().map(row).collect()
}

/// `listed`: nothing moves, so the card says of every app what its window would have shown.
fn words(closing: &Closing, listed: bool) -> Words {
    let (doing, anyway, waits) = match closing.how {
        SessionAction::LogOut => ("Logging out", "Log out anyway", "Logging out has to wait"),
        SessionAction::Restart => ("Restarting", "Restart anyway", "Restarting has to wait"),
        SessionAction::ShutDown => ("Shutting down", "Shut down anyway", "Shutting down has to wait"),
    };
    let of = |is: &dyn Fn(AppIs) -> bool| closing.apps.iter().filter(|app| is(app.is)).collect::<Vec<_>>();
    let (stay, awaited) = (of(&|is| matches!(is, AppIs::Stays | AppIs::Frozen)), of(&|is| is == AppIs::Asked));
    let cancel = (ClosingDid::Cancel, "Cancel".to_string());
    let anyway = (ClosingDid::Anyway, anyway.to_string());
    let everyone = if listed { rows(&closing.apps.iter().collect::<Vec<_>>()) } else { Vec::new() };
    match stay[..] {
        [one] => Words {
            title: format!("{} is still open", one.name),
            named: Some(one.name.clone()),
            under: if one.is == AppIs::Frozen { "It isn't responding." } else { "It may have unsaved work." }.into(),
            rows: everyone,
            buttons: vec![cancel, anyway, (ClosingDid::Go, "Go to it".into())],
        },
        [first, ..] => Words {
            title: format!("{} apps are still open", stay.len()),
            named: None,
            under: "The computer waits until you choose.".into(),
            rows: if listed { everyone } else { rows(&stay) },
            buttons: vec![cancel, anyway, (ClosingDid::Go, format!("Go to {}", first.name))],
        },
        [] if awaited.is_empty() && !closing.holds.is_empty() => Words {
            title: waits.into(),
            named: None,
            under: "Every app is closed.".into(),
            rows: closing.holds.iter().map(|(who, why)| Row { sign: Sign::Warns, name: who.clone(), what: why.clone() }).collect(),
            buttons: vec![cancel, anyway],
        },
        [] => {
            let mut names: Vec<&str> = awaited.iter().map(|app| app.name.as_str()).collect();
            names.dedup();
            let under = match (&names[..], awaited.len()) {
                ([], _) if closing.saves => "Finishing the recording".into(),
                ([], _) => "Every app is closed.".into(),
                ([one], 1) => format!("Waiting for {one} to close"),
                ([one, two], 2) if !listed => format!("Waiting for {one} and {two} to close"),
                (_, count) => format!("Waiting for {count} apps to close"),
            };
            Words { title: format!("{doing}…"), named: None, under, rows: everyone, buttons: vec![cancel] }
        }
    }
}

/// The marks' way out and the hands' turn, `ms` into the end: 0 to 1, and an angle.
fn end_look(how: SessionAction, ms: f32) -> [f32; 2] {
    let turns = if how == SessionAction::Restart { TURNS_MS } else { 0.0 };
    let turn = (ms / TURNS_MS).clamp(0.0, 1.0);
    let eased = turn * turn * (3.0 - 2.0 * turn);
    [((ms - turns) / GOES_OUT_MS).clamp(0.0, 1.0), if turns > 0.0 { eased * std::f32::consts::TAU } else { 0.0 }]
}

/// How long the end takes, in milliseconds.
pub fn end_takes(how: SessionAction) -> f32 {
    GOES_OUT_MS + if how == SessionAction::Restart { TURNS_MS } else { 0.0 }
}

impl ClosingRuntime {
    /// It is on the screen, or the end is.
    pub fn out(&self) -> bool {
        self.open || self.shown > 0.0 || self.ends.is_some()
    }

    /// Keys and presses are the card's.
    pub fn is_open(&self) -> bool {
        self.open
    }

    /// An app that is still open has the keys, until the card is pressed.
    pub fn lent(&self) -> bool {
        self.lent
    }

    pub fn ending(&self) -> bool {
        self.ends.is_some()
    }

    /// For the orb's shader: how far its marks have gone out, and how far its hands have turned.
    pub(crate) fn orb_look(&self) -> [f32; 2] {
        match (&self.told, self.ends) {
            (Some(told), Some(ms)) => end_look(told.how, ms),
            _ => [0.0; 2],
        }
    }

    /// How dark everything is at the end, 0 to 1. The world is dark before the last mark is out.
    pub fn dark(&self) -> f32 {
        (self.orb_look()[0] * 1.6).min(1.0)
    }

    fn first(&self) -> Option<ClosingDid> {
        self.words.buttons.last().map(|(did, _)| *did).filter(|did| *did == ClosingDid::Go)
    }

    fn step(&mut self, forward: bool) {
        let all: Vec<ClosingDid> = self.words.buttons.iter().map(|(did, _)| *did).collect();
        if all.is_empty() {
            return;
        }
        let to = match self.at.or(self.first()).and_then(|at| all.iter().position(|did| *did == at)) {
            // The first key shows where you are before it goes anywhere.
            Some(now) if self.at.is_none() => now,
            Some(now) => (now + if forward { 1 } else { all.len() - 1 }) % all.len(),
            None => 0,
        };
        self.at = Some(all[to]);
    }

    fn rows_that_fit(&self, zone: [f32; 4]) -> usize {
        let room = zone[3] * (1.0 - DOWN) - HEAD - FOOT - EDGE - 2.0 * ROWS_PAD - 12.0;
        ((room / ROW_H).floor() as usize).max(1)
    }

    /// The rows that are shown, and how many more there are.
    fn shown_rows(&self, zone: [f32; 4]) -> (&[Row], usize) {
        let (rows, fit) = (&self.words.rows[..], self.rows_that_fit(zone));
        match rows.len() > fit {
            true => (&rows[..fit - 1], rows.len() - (fit - 1)),
            false => (rows, 0),
        }
    }

    fn height(&self, zone: [f32; 4]) -> f32 {
        let (rows, more) = self.shown_rows(zone);
        let rows = rows.len() + (more > 0) as usize;
        FOOT + if rows > 0 { ROW_H * rows as f32 + 2.0 * ROWS_PAD + 12.0 } else { 0.0 }
    }

    pub(crate) fn report(&self) -> serde_json::Value {
        let words = &self.words;
        serde_json::json!({
            "open": self.open,
            "shown": self.shown,
            "title": words.title,
            "under": words.under,
            "rows": words.rows.iter().map(|row| [&row.name, &row.what]).collect::<Vec<_>>(),
            "buttons": words.buttons.iter().map(|(did, label)| serde_json::json!([format!("{did:?}"), label, self.hits.rect_of(|hit| hit == did)])).collect::<Vec<_>>(),
            "at": self.at.map(|at| format!("{at:?}")),
            "lent": self.lent,
            "ends": self.ends,
            "marks_out": self.orb_look()[0],
            "turned": self.orb_look()[1],
            "card": self.card,
        })
    }
}

impl Shell {
    /// Says how far it is. The card comes with the first word.
    pub fn show_closing(&mut self, closing: Closing) {
        if !self.closing.open {
            self.close_orb();
            self.close_menu();
            self.close_drawer();
            self.close_timer();
            let shown = self.closing.shown;
            self.closing = ClosingRuntime { open: true, shown, rest: self.closing.rest, asked_ms: self.now_ms, ..Default::default() };
        }
        let words = words(&closing, self.theme.still || self.theme.fades);
        let card = &mut self.closing;
        if words.buttons.iter().map(|(did, _)| did).ne(card.words.buttons.iter().map(|(did, _)| did)) {
            (card.at, card.pressed, card.asked_ms) = (None, None, self.now_ms);
        }
        (card.words, card.told) = (words, Some(closing));
    }

    /// Every light goes out.
    pub fn end_closing(&mut self, at_once: bool) {
        let all = self.closing.told.as_ref().map_or(0.0, |told| end_takes(told.how));
        self.closing.open = false;
        self.closing.ends = Some(if at_once { all } else { 0.0 });
    }

    /// Stopped: the card goes, or the lights come back.
    pub fn close_closing(&mut self) {
        let closing = &mut self.closing;
        (closing.open, closing.ends, closing.pressed, closing.lent) = (false, None, None, false);
    }

    pub fn closing_lends_keys(&mut self, lent: bool) {
        self.closing.lent = lent;
        self.closing.asked_ms = self.now_ms;
        if lent {
            self.closing.at = None;
        }
    }

    pub fn closing_contains(&self, point: Point) -> bool {
        self.closing.open && spatil_hud::widgets::inside(self.closing.card, point)
    }

    pub fn closing_key(&mut self, key: PasswordKey) -> Option<ClosingDid> {
        let card = &mut self.closing;
        if !card.open {
            return None;
        }
        match key {
            PasswordKey::Escape => return Some(ClosingDid::Cancel),
            PasswordKey::Next | PasswordKey::Down => card.step(true),
            PasswordKey::Previous | PasswordKey::Up => card.step(false),
            PasswordKey::Enter | PasswordKey::Space if self.now_ms - card.asked_ms < NO_ENTER_MS => {}
            PasswordKey::Enter | PasswordKey::Space => return card.at.or(card.first()),
        }
        None
    }

    pub fn closing_press(&mut self, point: Point) {
        self.closing.pressed = self.closing.hits.at(point);
    }

    /// A button came up where it went down.
    pub fn closing_release(&mut self, point: Point) -> Option<ClosingDid> {
        let pressed = self.closing.pressed.take().filter(|_| self.closing.open)?;
        (self.closing.hits.at(point) == Some(pressed)).then_some(pressed)
    }

    pub(crate) fn closing_motion(&mut self, point: Point) {
        self.closing.hovered = self.closing.hits.at(point);
    }

    pub(crate) fn tick_closing(&mut self, dt_ms: f32) -> Next {
        let (still, zone) = (self.theme.still, self.zone.to_f32());
        let card = &mut self.closing;
        if !card.out() {
            return Next::Rest;
        }
        let was = card.shown;
        let step = if still { 1.0 } else { dt_ms / FADE_MS };
        card.shown = if card.open { (was + step).min(1.0) } else { (was - step).max(0.0) };
        let to = card.height(zone);
        let there = still || self.theme.fades || was <= 0.0 || (to - card.rest).abs() < 0.5;
        card.rest = if there { to } else { mix(to, card.rest, (-GLIDES * dt_ms / 1000.0).exp()) };
        let mut moves = card.shown != card.open as u8 as f32 || card.rest != to;
        if let (Some(ms), Some(told)) = (card.ends.as_mut(), &card.told) {
            let all = end_takes(told.how);
            *ms = (*ms + dt_ms).min(all);
            moves |= *ms < all;
        }
        if !card.out() {
            *card = ClosingRuntime::default();
        }
        // The small clock on it goes on.
        Next::moving(moves).or(if card.open { self.after(f64::from((60.0 - self.seconds_of_day % 60.0) * 1000.0)) } else { Next::Rest })
    }

    pub(crate) fn draw_closing(&mut self, hud: &mut HudRenderer) {
        self.closing.hits.clear();
        if self.closing.shown <= 0.0 {
            return;
        }
        let mut canvas = Canvas::new(&self.theme.font, self.hud_log.enabled());
        canvas.alpha = self.closing.shown;
        let (card, hits) = self.draw_closing_card(&mut canvas);
        (self.closing.card, self.closing.hits) = (card, hits);
        self.commit_canvas(hud, canvas);
    }

    fn draw_closing_card(&self, c: &mut Canvas) -> ([f32; 4], HitList<ClosingDid>) {
        let (card, zone, mut hits) = (&self.closing, self.zone.to_f32(), HitList::default());
        let width = WIDTH.min(zone[2] - 2.0 * EDGE);
        let [x, y] = [zone[0] + (zone[2] - width) * 0.5, zone[1] + (zone[3] * DOWN).max(EDGE)].map(f32::round);
        let all = [x, y, width, HEAD + card.rest.round()];
        surface(c, "closing", all, corner::CARD);
        c.svg("closing.clock", clock(self.time_shown()), [x + CLOCK[0], y + CLOCK[1], CLOCK[2], CLOCK[2]]);
        let (words, room) = (&card.words, width - TEXT_X - PAD);
        let title = match &words.named {
            Some(name) => {
                let after = &words.title[name.len()..];
                format!("{}{after}", text::fit(name, &c.font, size::text::CARD_TITLE, 600, room - c.measure(after, size::text::CARD_TITLE, 600, 0.0)).0)
            }
            None => words.title.clone(),
        };
        line(c, &title, x + TEXT_X, y + 19.0, 24.0, 18.0, 600, INK.rgba());
        let under = text::fit(&words.under, &c.font, size::text::CARD_QUIET, 400, room).0;
        line(c, &under, x + TEXT_X, y + 43.0, 18.0, 13.5, 400, QUIET.rgba());

        c.begin_clip(all);
        let (rows, more) = card.shown_rows(zone);
        if !rows.is_empty() {
            let count = rows.len() + (more > 0) as usize;
            let list = [x + PAD, y + HEAD, width - 2.0 * PAD, ROW_H * count as f32 + 2.0 * ROWS_PAD];
            c.plate("closing.rows", list, corner::ROW, PLATE);
            for (i, row) in rows.iter().enumerate() {
                draw_row(c, row, [list[0] + 14.0, list[1] + ROWS_PAD + ROW_H * i as f32, list[2] - 28.0, ROW_H]);
            }
            if more > 0 {
                let top = list[1] + ROWS_PAD + ROW_H * rows.len() as f32;
                line(c, &format!("and {more} more"), list[0] + 14.0 + SIGN + 10.0, top, ROW_H, 13.5, 400, QUIET.rgba());
            }
        }
        let (mut right, top) = (x + width - PAD, all[1] + all[3] - FOOT);
        for (did, label) in words.buttons.iter().rev() {
            let first = *did == ClosingDid::Go;
            let (fill, ink, weight) = if first { (INK, DARK_INK, 600) } else { (KEY, INK, 500) };
            let label = match label.strip_prefix("Go to ") {
                Some(name) => format!("Go to {}", text::fit(name, &c.font, size::text::CARD, weight, NAME_ON_BUTTON).0),
                None => label.clone(),
            };
            let wide = (c.measure(&label, size::text::CARD, weight, 0.0) + 2.0 * pad::CARD_BUTTON).round();
            right -= wide;
            let rect = [right, top, wide, BUTTON_H];
            let fill = if card.hovered == Some(*did) && !first { fill.hovered() } else { fill };
            c.plate("closing.button", rect, corner::CARD_BUTTON, fill);
            centred_text(c, "closing.button", &label, rect, size::text::CARD, weight, paint(ink));
            if card.at == Some(*did) && card.open && !card.lent {
                focus_ring(c, rect, corner::CARD_BUTTON);
            }
            hits.push(*did, rect);
            right -= 10.0;
        }
        c.end_clip();
        (all, hits)
    }
}

fn draw_row(c: &mut Canvas, row: &Row, [x, y, w, h]: [f32; 4]) {
    let sign = [x, y + (h - SIGN) * 0.5, SIGN, SIGN];
    match row.sign {
        Sign::Warns => warning_sign(c, "closing.sign", sign),
        Sign::Gone => c.svg("closing.sign", check(), sign),
        Sign::Open => telling_sign(c, "closing.sign", sign),
    }
    let left = x + SIGN + 10.0;
    let room = x + w - left;
    let (name, wide) = text::fit(&row.name, &c.font, 14.5, 400, room * 0.55);
    line(c, &name, left, y, h, 14.5, 400, INK.rgba());
    let (what, far) = text::fit(&row.what, &c.font, size::text::CARD_QUIET, 400, room - wide - 16.0);
    line(c, &what, x + w - far, y, h, 13.5, 400, QUIET.rgba());
}

/// The orb's face as a picture, to the minute.
fn clock(seconds_of_day: f32) -> String {
    let minutes = (seconds_of_day / 60.0).floor();
    let marks: String = (0..12)
        .map(|i| {
            let (to, ink, wide) = if i % 3 == 0 { (11.0, INK, 2.2) } else { (8.5, QUIET, 1.4) };
            format!(r#"<line x1="30" y1="4.5" x2="30" y2="{to}" transform="rotate({} 30 30)" stroke="{ink}" stroke-width="{wide}" opacity=".8"/>"#, i * 30)
        })
        .collect();
    let hand = |angle: f32, far: f32, wide: f32| {
        format!(r#"<line x1="30" y1="30" x2="30" y2="{}" transform="rotate({angle:.1} 30 30)" stroke="{INK}" stroke-width="{wide}" stroke-linecap="round"/>"#, 30.0 - far)
    };
    let hands = hand(minutes * 0.5 % 360.0, 14.0, 3.0) + &hand(minutes * 6.0 % 360.0, 22.0, 2.4);
    format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="60" height="60" viewBox="0 0 60 60"><circle cx="30" cy="30" r="28" fill="{}" stroke="{}" stroke-width=".8"/>{marks}{hands}<circle cx="30" cy="30" r="2.6" fill="{}"/></svg>"#,
        Tone::OrbFace,
        Tone::Raised,
        Tone::AccentLine,
    )
}

#[cfg(test)]
#[path = "tests/closing.rs"]
mod tests;
