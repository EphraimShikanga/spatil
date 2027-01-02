//! The card that asks for a password. It knows how many letters were typed, never which.

use spatil_hud::canvas::Canvas;
use spatil_hud::render::panel::PanelInstance;
use spatil_hud::render::{HudContents, HudRenderer};
use spatil_hud::text;
use spatil_hud::tone::{Edge, Tone, paint};
use spatil_hud::widgets::{HitList, centred_text, focus_ring};
use spatil_hud::size::{self, corner, height, pad};

use crate::choosing::{INK, KEY, QUIET, surface};
use crate::flight::{self, Crossing, Pose, Stand, mix};
use crate::frame::OrbFrame;
use crate::geom::Point;
use crate::tuck::Tucked;
use crate::{Next, Shell};

const WIDTH: f32 = 480.0;
/// Between the card and the edges of a small screen.
const EDGE: f32 = pad::EDGE;
/// How far down the screen it opens, as a share of its height. The app drawer opens there too.
const DOWN: f32 = 0.14;
/// Behind it the screen gets at least this dark, whatever the drawer is set to.
const DARKEST: f32 = 0.55;

const PAD: f32 = pad::ASKS;
const HEAD: f32 = 66.0;
const ORB: [f32; 2] = [36.0, 40.0];
const TEXT_X: f32 = 72.0;
const BUTTON_H: f32 = height::CARD_BUTTON;
const FOOT: f32 = BUTTON_H + 22.0;
const FIELD_H: f32 = 44.0;
/// As much of the field as the magnifier keeps in sight.
const FIELD_START: f32 = 120.0;
const PERSON_H: f32 = height::CARD_ROW;
const DOT: f32 = 8.0;
const DOT_STEP: f32 = 14.0;
const SIGN: f32 = 16.0;
/// How fast the bottom edge and a scrolled middle follow, per second.
const GLIDES: f32 = 16.0;
const NOTCH: f32 = 60.0;
/// More of the system's own lines than this would push the rest away.
const MOST_SAID: usize = 4;
/// Enter does nothing for this long after the card comes: you may have been typing to an app.
const NO_ENTER_MS: f64 = 1000.0;

const PLATE: Tone = Tone::Plate;
const FIELD: Tone = Tone::Well;
const ACCENT: Tone = Tone::AccentLine;
const AMBER: Tone = Tone::Amber;
const REST: Tone = Tone::Hollow;

pub const NOBODY: &str = "It doesn't say which program asks";
const WRONG: &str = "That password isn't right. Try again.";
const BROKEN: &str = "The password couldn't be checked.";
const CAPS: &str = "Caps Lock is on.";
/// What a picture, a recording or a shared screen has in the card's place.
const NOTE: [&str; 2] = ["Spatil is asking for a password", "It isn't shown here."];

/// What the card says, for as long as it is there.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Asked {
    /// The program that asks, if anybody knows.
    pub from: Option<String>,
    /// What for, in the system's words.
    pub wants: String,
    pub people: Vec<String>,
    /// The small print: a name and a value each.
    pub facts: Vec<(&'static str, String)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PasswordKey {
    Next,
    Previous,
    Up,
    Down,
    Enter,
    /// Where there is no text to put it in.
    Space,
    Escape,
}

/// What the host has to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Did {
    Answer,
    Refuse,
    Again,
    Person(usize),
}

/// What can be pressed, and where the keys are.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Spot {
    Field,
    Person(usize),
    Details,
    Refuse,
    Allow,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Phase {
    /// The system hasn't asked for anything yet.
    #[default]
    Starts,
    Wants,
    Checks,
    /// It gave up by itself.
    Broken,
}

/// Something in the card's middle, placed from the middle's own top left corner.
#[derive(Debug, Clone, PartialEq)]
enum Part {
    Wants,
    Label(String),
    Person(usize),
    Field,
    /// Words with a sign: amber for what went wrong.
    Says(String, bool),
    Facts,
}

#[derive(Default)]
pub struct PasswordRuntime {
    clock: f32,
    fades: bool,
    open: bool,
    opened_ms: f64,
    crossing: Option<Crossing>,
    pose: Option<Pose>,
    asked: Asked,
    label: String,
    phase: Phase,
    letters: usize,
    wrong: bool,
    /// The system's own words, and whether they are bad news.
    said: Vec<(String, bool)>,
    person: usize,
    caps: bool,
    layout: Option<String>,
    facts: bool,
    at: Option<Spot>,
    pressed: Option<Spot>,
    hovered: Option<Spot>,
    scroll: f32,
    scrolls_to: f32,
    /// How tall everything under the head is, on its way to what it should be.
    rest: f32,
    hits: HitList<Spot>,
}

fn stand(zone: [f32; 4]) -> Stand {
    let width = WIDTH.min(zone[2] - 2.0 * EDGE).max(HEAD);
    let top = (zone[3] * DOWN).min(zone[3] - HEAD - FOOT - 3.0 * EDGE).max(EDGE);
    let [x, y] = [zone[0] + (zone[2] - width) * 0.5, zone[1] + top].map(f32::round);
    Stand { head: [x, y, width, HEAD], orb: ORB }
}

/// "Password:" is asked for by name. Anything else is the system's own word for it.
fn label(asks: &str, person: &str) -> String {
    let asks = asks.trim().trim_end_matches(':').trim();
    match asks.is_empty() || asks.eq_ignore_ascii_case("password") {
        true => format!("Password for {person}"),
        false => asks.to_string(),
    }
}

fn lines(said: &str, font: &str, size: f32, width: f32) -> Vec<String> {
    text::wrap(said, font, size, 400, width, 12)
}

impl PasswordRuntime {
    /// It is on screen, or on its way.
    pub fn out(&self) -> bool {
        self.open || self.clock > 0.0
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    /// The orb has left its own monitor for the card's.
    pub fn crossed(&self) -> bool {
        self.crossing.is_some() && flight::crossed(self.clock, self.fades)
    }

    pub(crate) fn flown(&self) -> bool {
        self.clock > 0.0
    }

    pub(crate) fn gathered(&self) -> f32 {
        flight::gathered(self.clock, self.fades)
    }

    /// Something can be typed, or was and is being checked.
    fn has_field(&self) -> bool {
        match self.phase {
            Phase::Starts => self.said.is_empty() || self.wrong,
            Phase::Wants | Phase::Checks => true,
            Phase::Broken => false,
        }
    }

    /// Letters go into the field.
    pub fn takes_text(&self) -> bool {
        self.open && self.has_field() && self.phase != Phase::Checks
    }

    /// Whose password it asks for, by their place among the people.
    pub fn person(&self) -> usize {
        self.person
    }

    /// A space is a letter here, and not a press.
    pub fn at_the_field(&self) -> bool {
        self.spot() == Spot::Field
    }

    fn can_allow(&self) -> bool {
        match self.phase {
            Phase::Wants => self.letters > 0,
            Phase::Broken => true,
            _ => false,
        }
    }

    fn spots(&self) -> Vec<Spot> {
        let mut out = Vec::new();
        if self.asked.people.len() > 1 {
            out.push(Spot::Person(self.person));
        }
        if self.has_field() {
            out.push(Spot::Field);
        }
        out.extend([Spot::Details, Spot::Refuse]);
        if self.has_field() || self.phase == Phase::Broken {
            out.push(Spot::Allow);
        }
        out
    }

    /// Where the keys are: what was chosen, while it is there.
    fn spot(&self) -> Spot {
        let spots = self.spots();
        let usual = match self.phase {
            Phase::Broken => Spot::Allow,
            _ if self.has_field() => Spot::Field,
            _ => Spot::Refuse,
        };
        let at = match self.at {
            Some(Spot::Person(_)) => Some(Spot::Person(self.person)),
            at => at,
        };
        at.filter(|at| spots.contains(at)).unwrap_or(usual)
    }

    fn step(&mut self, forward: bool) {
        let spots = self.spots();
        let now = spots.iter().position(|spot| *spot == self.spot()).unwrap_or(0);
        let to = if forward { now + 1 } else { now + spots.len() - 1 };
        self.at = Some(spots[to % spots.len()]);
    }

    fn says(&self) -> Vec<(String, bool)> {
        let mut out = Vec::new();
        let bad = self.said.iter().any(|(_, bad)| *bad);
        if self.phase == Phase::Broken && !bad {
            out.push((BROKEN.to_string(), true));
        } else if self.wrong && !bad {
            out.push((WRONG.to_string(), true));
        }
        if self.phase != Phase::Checks {
            out.extend(self.said.iter().cloned());
        }
        if self.caps && self.has_field() {
            out.push((CAPS.to_string(), false));
        }
        out
    }

    /// What is in the middle of a card this wide, and how tall that is.
    fn parts(&self, font: &str, width: f32) -> (Vec<(Part, [f32; 4])>, f32) {
        let room = width - 2.0 * PAD;
        let mut out = Vec::new();
        let mut y = 12.0;
        let mut put = |part: Part, gap: f32, height: f32| {
            y += gap;
            out.push((part, [PAD, y, room, height]));
            y += height;
        };
        put(Part::Wants, 0.0, 21.0 * lines(&self.asked.wants, font, 15.0, room).len() as f32);
        if self.asked.people.len() > 1 {
            put(Part::Label("Who allows it?".into()), 16.0, 18.0);
            for i in 0..self.asked.people.len() {
                put(Part::Person(i), if i == 0 { 6.0 } else { 4.0 }, PERSON_H);
            }
        }
        if self.has_field() {
            put(Part::Label(self.label.clone()), 16.0, 18.0);
            put(Part::Field, 6.0, FIELD_H);
        }
        for (words, bad) in self.says() {
            let height = 19.0 * lines(&words, font, 13.5, room - SIGN - 8.0).len() as f32;
            put(Part::Says(words, bad), 10.0, height);
        }
        if self.facts {
            let rows: usize = self.asked.facts.iter().map(|(_, value)| fact_lines(value, font, room).len()).sum();
            put(Part::Facts, 14.0, 20.0 + 19.0 * rows as f32);
        }
        // Room for the ring round the last one.
        (out, y + 8.0)
    }

    /// The most that fits under the head in `zone`, and what the card needs of it.
    fn room(&self, font: &str, zone: [f32; 4]) -> (f32, f32) {
        let [_, y, width, _] = stand(zone).head;
        let most = (zone[1] + zone[3] - y - HEAD - EDGE).max(FOOT);
        (most, (self.parts(font, width).1 + 12.0 + FOOT).min(most))
    }

    fn furthest(&self, font: &str, zone: [f32; 4]) -> f32 {
        let width = stand(zone).head[2];
        (self.parts(font, width).1 + 12.0 + FOOT - self.room(font, zone).0).max(0.0)
    }

    /// The middle scrolls until what the keys are on is in sight.
    fn show_spot(&mut self, font: &str, zone: [f32; 4]) {
        let width = stand(zone).head[2];
        let spot = self.spot();
        let is_it = |part: &Part| match part {
            Part::Field => spot == Spot::Field,
            Part::Person(i) => spot == Spot::Person(*i),
            _ => false,
        };
        let Some((_, rect)) = self.parts(font, width).0.into_iter().find(|(part, _)| is_it(part)) else { return };
        let sight = self.room(font, zone).1 - 12.0 - FOOT;
        self.scrolls_to = self.scrolls_to.clamp((rect[1] + rect[3] + 8.0 - sight).max(0.0), (rect[1] - 30.0).max(0.0).max(rect[1] + rect[3] + 8.0 - sight));
    }

    fn forget(&mut self) {
        *self = Self { clock: self.clock, fades: self.fades, pose: self.pose, ..Self::default() };
    }

    fn tick(&mut self, dt: f32, theme: &crate::Theme, zone: [f32; 4], waits: bool) -> bool {
        self.fades = theme.fades;
        let was = self.clock;
        self.clock = flight::tick(self.clock, self.open, dt, theme.still, theme.drawer_s, waits);
        if !self.out() {
            if was > 0.0 {
                self.forget();
            }
            return false;
        }
        let to = self.room(&theme.font, zone).1;
        let there = theme.fades || was <= 0.0 || (to - self.rest).abs() < 0.5;
        self.rest = if there { to } else { mix(to, self.rest, (-GLIDES * dt).exp()) };
        self.scrolls_to = self.scrolls_to.clamp(0.0, self.furthest(&theme.font, zone));
        let far = self.scrolls_to - self.scroll;
        self.scroll = if theme.fades || far.abs() < 0.5 { self.scrolls_to } else { mix(self.scrolls_to, self.scroll, (-GLIDES * dt).exp()) };
        self.clock != self.open as u8 as f32 || self.rest != to || self.scroll != self.scrolls_to
    }
}

fn fact_lines(value: &str, font: &str, room: f32) -> Vec<String> {
    lines(value, font, 12.5, room - 28.0 - 86.0)
}

fn sign(bad: bool) -> String {
    let (ink, shape) = match bad {
        true => (AMBER, r#"<path d="M8 1.6 15 14H1Z" fill="none" stroke="INK" stroke-width="1.6" stroke-linejoin="round"/><path d="M8 6v4M8 11.6v.6" stroke="INK" stroke-width="1.7" stroke-linecap="round"/>"#),
        false => (QUIET, r#"<circle cx="8" cy="8" r="6.6" fill="none" stroke="INK" stroke-width="1.5"/><path d="M8 7.4v4M8 4.6v.5" stroke="INK" stroke-width="1.7" stroke-linecap="round"/>"#),
    };
    format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16">{}</svg>"#, shape.replace("INK", &ink.to_string()))
}

pub(crate) fn check() -> String {
    format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16"><path d="m3 8.5 3.4 3.4L13 4.8" fill="none" stroke="{INK}" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/></svg>"#)
}

fn arrow(down: bool) -> String {
    let way = if down { "m2.5 4.5 3.5 3.5 3.5-3.5" } else { "m4.5 2.5 3.5 3.5-3.5 3.5" };
    format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="12" height="12" viewBox="0 0 12 12"><path d="{way}" fill="none" stroke="{QUIET}" stroke-width="1.6" stroke-linecap="round"/></svg>"#)
}

/// The warning sign and the rest of a line with one, for whoever else warns.
pub fn warning_sign(c: &mut Canvas, id: &str, rect: [f32; 4]) {
    c.svg(id, sign(true), rect);
}

/// The sign of a line that only tells.
pub(crate) fn telling_sign(c: &mut Canvas, id: &str, rect: [f32; 4]) {
    c.svg(id, sign(false), rect);
}

impl Shell {
    /// `crossing` when it opens on another monitor than the orb's.
    pub fn open_password(&mut self, asked: Asked, crossing: Option<Crossing>) {
        let (now, flown) = (self.now_ms, self.password.flown());
        self.close_orb();
        self.close_menu();
        self.close_drawer();
        self.close_timer();
        let password = &mut self.password;
        password.forget();
        if !flown {
            password.crossing = crossing;
        }
        password.label = label("", asked.people.first().map_or("you", |name| name));
        (password.asked, password.open, password.opened_ms) = (asked, true, now);
    }

    pub fn close_password(&mut self) {
        self.password.open = false;
        (self.password.pressed, self.password.letters) = (None, 0);
    }

    /// It is gone at once.
    pub fn drop_password(&mut self) {
        self.password = PasswordRuntime::default();
    }

    /// The system waits for a line of text, and this is its word for it.
    pub fn password_wanted(&mut self, asks: &str) {
        let name = self.password.asked.people.get(self.password.person).cloned().unwrap_or_default();
        (self.password.label, self.password.phase) = (label(asks, &name), Phase::Wants);
    }

    pub fn password_said(&mut self, words: &str, bad: bool) {
        let line = (words.trim().to_string(), bad);
        if line.0.is_empty() || self.password.said.contains(&line) {
            return;
        }
        self.password.said.push(line);
        if self.password.said.len() > MOST_SAID {
            self.password.said.remove(0);
        }
    }

    pub fn password_wrong(&mut self) {
        (self.password.phase, self.password.wrong, self.password.letters) = (Phase::Starts, true, 0);
        self.password.at = None;
    }

    pub fn password_broken(&mut self) {
        (self.password.phase, self.password.letters, self.password.at) = (Phase::Broken, 0, None);
    }

    /// Another try, or another person's.
    pub fn password_starts(&mut self, person: usize) {
        let password = &mut self.password;
        (password.person, password.phase, password.letters, password.wrong) = (person, Phase::Starts, 0, false);
        password.said.clear();
        password.label = label("", password.asked.people.get(person).map_or("you", |name| name));
    }

    /// What was typed is on its way to the system.
    pub fn password_checks(&mut self) {
        (self.password.phase, self.password.wrong) = (Phase::Checks, false);
        self.password.said.clear();
    }

    pub fn password_letters(&mut self, letters: usize) {
        self.password.letters = letters;
        self.password.at = Some(Spot::Field);
        self.password.show_spot(&self.theme.font, self.zone.to_f32());
    }

    /// Caps Lock, and the keyboard's layout when there are several.
    pub fn password_keyboard(&mut self, caps: bool, layout: Option<String>) {
        (self.password.caps, self.password.layout) = (caps, layout);
    }

    pub fn password_key(&mut self, key: PasswordKey) -> Option<Did> {
        if !self.password.open {
            return None;
        }
        let spot = self.password.spot();
        let did = match key {
            PasswordKey::Escape => Some(Did::Refuse),
            PasswordKey::Enter if self.now_ms - self.password.opened_ms < NO_ENTER_MS => None,
            PasswordKey::Enter if matches!(spot, Spot::Field | Spot::Person(_)) => self.press_spot(Spot::Allow),
            PasswordKey::Enter | PasswordKey::Space => self.press_spot(spot),
            PasswordKey::Next | PasswordKey::Previous => {
                self.password.step(key == PasswordKey::Next);
                None
            }
            PasswordKey::Up | PasswordKey::Down => match spot {
                Spot::Person(at) if key == PasswordKey::Up => at.checked_sub(1).and_then(|at| self.press_spot(Spot::Person(at))),
                Spot::Person(at) => self.press_spot(Spot::Person(at + 1)),
                _ => None,
            },
        };
        self.password.show_spot(&self.theme.font, self.zone.to_f32());
        did
    }

    fn press_spot(&mut self, spot: Spot) -> Option<Did> {
        let password = &mut self.password;
        match spot {
            Spot::Field => password.at = Some(Spot::Field),
            Spot::Details => {
                password.facts = !password.facts;
                password.at = Some(Spot::Details);
                if password.facts {
                    password.scrolls_to = f32::MAX;
                }
            }
            Spot::Refuse => return Some(Did::Refuse),
            Spot::Allow if password.can_allow() => {
                return Some(if password.phase == Phase::Broken { Did::Again } else { Did::Answer });
            }
            Spot::Allow => {}
            Spot::Person(at) if at < password.asked.people.len() => {
                password.at = Some(spot);
                if at != password.person && password.phase != Phase::Checks {
                    return Some(Did::Person(at));
                }
            }
            Spot::Person(_) => {}
        }
        None
    }

    pub fn password_press(&mut self, point: Point) {
        self.password.pressed = self.password.hits.at(point);
    }

    /// A button came up where it went down.
    pub fn password_release(&mut self, point: Point) -> Option<Did> {
        let pressed = self.password.pressed.take().filter(|_| self.password.open)?;
        (self.password.hits.at(point) == Some(pressed)).then(|| self.press_spot(pressed)).flatten()
    }

    pub(crate) fn password_motion(&mut self, point: Point) {
        self.password.hovered = self.password.hits.at(point);
    }

    pub fn password_scroll(&mut self, notches: f32, pixels: f32) {
        self.password.scrolls_to += notches * NOTCH + pixels;
        self.password.scrolls_to = self.password.scrolls_to.clamp(0.0, self.password.furthest(&self.theme.font, self.zone.to_f32()));
    }

    pub(crate) fn tick_password(&mut self, dt: f32) -> Next {
        let waits = self.orb.open_value() > 0.05 || self.drawer.out();
        Next::moving(self.password.tick(dt, &self.theme, self.zone.to_f32(), waits))
    }

    /// The left end of the field, where the first letters go.
    pub(crate) fn password_field(&self) -> Option<[f32; 4]> {
        let [x, y, w, h] = self.password.hits.rect_of(|hit| *hit == Spot::Field)?;
        Some([x, y, w.min(FIELD_START), h])
    }

    /// The card, without a word of what is in it or how much was typed.
    pub fn password_report(&self) -> serde_json::Value {
        let password = &self.password;
        serde_json::json!({
            "open": password.open,
            "clock": password.clock,
            "card": password.pose.filter(|pose| pose.shown > 0.0).map(|pose| pose.card),
            "phase": match password.phase {
                Phase::Starts => "starts",
                Phase::Wants => "wants",
                Phase::Checks => "checks",
                Phase::Broken => "broken",
            },
        })
    }

    /// What the card says and where its buttons are, for tests. Never the letters, nor how many.
    pub fn password_contents(&self) -> serde_json::Value {
        let password = &self.password;
        let rect = |spot: Spot| password.hits.rect_of(|hit| *hit == spot);
        serde_json::json!({
            "from": password.asked.from,
            "wants": password.asked.wants,
            "people": password.asked.people,
            "person": password.person,
            "facts": password.asked.facts,
            "details": password.facts,
            "label": password.has_field().then_some(&password.label),
            "says": password.says(),
            "layout": password.layout,
            "at": format!("{:?}", password.spot()),
            "can_allow": password.can_allow(),
            "rects": {
                "field": rect(Spot::Field), "details": rect(Spot::Details), "refuse": rect(Spot::Refuse), "allow": rect(Spot::Allow),
                "people": (0..password.asked.people.len()).map(|i| rect(Spot::Person(i))).collect::<Vec<_>>(),
            },
        })
    }

    /// How dark its monitor is behind it.
    pub fn password_dim(&self) -> f32 {
        self.theme.drawer_dim.max(DARKEST) * self.password.pose.map_or(0.0, |pose| pose.fly)
    }

    pub(crate) fn pose_password(&mut self, home: Tucked) -> Tucked {
        let home = if self.params.enabled { home } else { Tucked { opacity: 0.0, ..home } };
        let (home, leaves) = self.leaving(home, self.password.out(), self.password.gathered());
        let password = &mut self.password;
        let at = stand(self.zone.to_f32());
        password.pose = password.flown().then(|| flight::pose(password.clock, leaves, home, at, password.rest, password.crossing, password.fades));
        password.pose.map_or(home, |pose| pose.orb)
    }

    /// What anybody but you sees in the card's place. It is the same whatever you do.
    pub(crate) fn draw_password_note(&mut self, hud: &mut HudRenderer) {
        let Some(pose) = self.password.pose.filter(|pose| pose.shown > 0.0) else { return };
        let mut c = Canvas::new(&self.theme.font, self.hud_log.enabled());
        c.alpha = pose.shown;
        let wide = c.measure(NOTE[0], size::text::TITLE, 500, 0.0).max(c.measure(NOTE[1], size::text::NORMAL, 400, 0.0));
        let zone = self.zone.to_f32();
        let size = [(wide + 44.0).round(), 74.0];
        let [x, y] = [(zone[0] + (zone[2] - size[0]) * 0.5).round(), stand(zone).head[1]];
        surface(&mut c, "password.note", [x, y, size[0], size[1]], 16.0);
        centred_text(&mut c, "password.note.what", NOTE[0], [x, y + 14.0, size[0], 24.0], size::text::TITLE, 500, INK.rgba());
        centred_text(&mut c, "password.note.why", NOTE[1], [x, y + 40.0, size[0], 18.0], size::text::NORMAL, 400, QUIET.rgba());
        self.commit_canvas(hud, c);
    }

    /// The card itself and the orb on it, kept apart from everything that is drawn for others. None: there is none.
    pub fn draw_private(&mut self, hud: &mut HudRenderer) -> Option<(HudContents, OrbFrame)> {
        let pose = self.password.pose?;
        let mut frame = self.frame.clone()?;
        let others = hud.swap_contents(HudContents::default());
        self.password.hits.clear();
        if pose.shown > 0.0 {
            (frame.card, frame.card_radius) = (pose.card, pose.radius);
            (frame.surface_alpha, frame.shadow) = (pose.shown, [0.6 * pose.shown, 24.0, 60.0]);
            // Nothing of it in the layout log.
            let mut canvas = Canvas::new(&self.theme.font, false);
            let hits = self.draw_card_of(&mut canvas, pose);
            self.password.hits = hits;
            spatil_hud::canvas::commit(hud, &mut Default::default(), canvas);
        }
        Some((hud.swap_contents(others), frame))
    }

    fn draw_card_of(&self, c: &mut Canvas, pose: Pose) -> HitList<Spot> {
        let password = &self.password;
        let [x, y, width, height] = pose.card;
        let mut hits = HitList::default();
        c.alpha = pose.text;
        let from = password.asked.from.as_ref().map_or_else(|| NOBODY.to_string(), |app| format!("Asked from {app}"));
        let (from, _) = text::fit(&from, &c.font, size::text::CARD_QUIET, 400, width - TEXT_X - PAD);
        line(c, "Password needed", x + TEXT_X, y + 19.0, 24.0, 18.0, 600, INK.rgba());
        line(c, &from, x + TEXT_X, y + 43.0, 18.0, 13.5, 400, QUIET.rgba());

        let middle = [x, y + HEAD, width, (height - HEAD - FOOT - 12.0).max(0.0)];
        let ring = password.open.then_some(password.spot());
        c.begin_clip(middle);
        for (part, at) in password.parts(&c.font.clone(), width).0 {
            let rect = [x + at[0], middle[1] + at[1] - password.scroll, at[2], at[3]];
            if rect[1] >= middle[1] + middle[3] || rect[1] + rect[3] <= middle[1] {
                continue;
            }
            self.draw_part(c, &part, rect);
            let spot = match part {
                Part::Field => Spot::Field,
                Part::Person(i) => Spot::Person(i),
                _ => continue,
            };
            // Only what is in sight can be clicked.
            let top = rect[1].max(middle[1]);
            hits.push(spot, [rect[0], top, rect[2], (rect[1] + rect[3]).min(middle[1] + middle[3]) - top]);
            if ring == Some(spot) && spot != Spot::Field {
                focus_ring(c, rect, 10.0);
            }
        }
        c.end_clip();
        if password.scroll > 0.5 {
            c.plate("edge", [x, middle[1], width, size::LINE], 0.0, Tone::Cut);
        }
        if password.scroll + 0.5 < password.furthest(&c.font, self.zone.to_f32()) {
            c.plate("edge", [x, middle[1] + middle[3], width, size::LINE], 0.0, Tone::Cut);
        }
        self.draw_password_foot(c, [x, y + height - FOOT, width, FOOT], ring, &mut hits);
        hits
    }

    fn draw_part(&self, c: &mut Canvas, part: &Part, rect: [f32; 4]) {
        let password = &self.password;
        let [x, y, w, _] = rect;
        match part {
            Part::Wants => {
                for (i, words) in lines(&password.asked.wants, &c.font.clone(), 15.0, w).iter().enumerate() {
                    line(c, words, x, y + 21.0 * i as f32, 21.0, 15.0, 400, INK.rgba());
                }
            }
            Part::Label(words) => {
                let (words, _) = text::fit(words, &c.font, size::text::NORMAL, 400, w);
                line(c, &words, x, y, 18.0, 13.0, 400, QUIET.rgba());
            }
            Part::Person(i) => {
                let chosen = *i == password.person;
                if chosen || password.hovered == Some(Spot::Person(*i)) {
                    c.plate("person", rect, 10.0, if chosen { KEY } else { PLATE });
                }
                c.edge(rect, 10.0, if chosen { Edge::Chosen } else { Edge::Plain });
                let (name, _) = text::fit(&password.asked.people[*i], &c.font, size::text::CARD, 400, w - 56.0);
                line(c, &name, x + 14.0, y, PERSON_H, 14.0, 400, INK.rgba());
                if chosen {
                    c.svg("check", check(), [x + w - 14.0 - SIGN, y + (PERSON_H - SIGN) * 0.5, SIGN, SIGN]);
                }
            }
            Part::Field => self.draw_field(c, rect),
            Part::Says(words, bad) => {
                c.svg("sign", sign(*bad), [x, y + 1.5, SIGN, SIGN]);
                for (i, words) in lines(words, &c.font.clone(), 13.5, w - SIGN - 8.0).iter().enumerate() {
                    line(c, words, x + SIGN + 8.0, y + 19.0 * i as f32, 19.0, 13.5, 400, INK.rgba());
                }
            }
            Part::Facts => {
                c.plate("facts", rect, corner::ROW, PLATE);
                let mut top = y + 10.0;
                for (name, value) in &password.asked.facts {
                    line(c, name, x + 14.0, top, 19.0, 12.5, 400, QUIET.rgba());
                    for words in fact_lines(value, &c.font.clone(), w) {
                        line(c, &words, x + 14.0 + 86.0, top, 19.0, 12.5, 400, INK.rgba());
                        top += 19.0;
                    }
                }
            }
        }
    }

    fn draw_field(&self, c: &mut Canvas, rect: [f32; 4]) {
        let password = &self.password;
        let [x, y, w, h] = rect;
        let checks = password.phase == Phase::Checks;
        let edge = match () {
            _ if checks => REST,
            _ if password.wrong => AMBER,
            _ if password.at_the_field() => ACCENT,
            _ => REST,
        };
        c.plate("field", rect, corner::CARD_BUTTON, FIELD);
        c.panel("field.edge", "outline", PanelInstance::outline(rect, corner::CARD_BUTTON, 1.5, paint(edge)), None);
        let mut right = x + w - 14.0;
        if let Some(layout) = &password.layout {
            let wide = c.measure(layout, size::text::ROW, 400, 0.0) + 16.0;
            right -= wide;
            c.plate("layout", [right, y + (h - 22.0) * 0.5, wide, 22.0], corner::CAP, KEY);
            line(c, layout, right + 8.0, y, h, 12.5, 400, QUIET.rgba());
            right -= 10.0;
        }
        // The last ones stay in sight.
        let left = x + 14.0;
        let fits = ((right - left - 4.0) / DOT_STEP).floor().max(1.0) as usize;
        let dots = password.letters.min(fits);
        let ink = if checks { QUIET.rgba() } else { INK.rgba() };
        for i in 0..dots {
            c.plate("dot", [left + DOT_STEP * i as f32, y + (h - DOT) * 0.5, DOT, DOT], DOT * 0.5, ink);
        }
        if !checks && password.at_the_field() && password.open {
            c.plate("caret", [left + DOT_STEP * dots as f32, y + (h - 22.0) * 0.5, 1.5, 22.0], 0.0, INK);
        }
    }

    fn draw_password_foot(&self, c: &mut Canvas, [x, y, width, _]: [f32; 4], ring: Option<Spot>, hits: &mut HitList<Spot>) {
        let password = &self.password;
        let checks = password.phase == Phase::Checks;
        let allow = match password.phase {
            Phase::Checks => "Checking…",
            Phase::Broken => "Try again",
            _ => "Allow",
        };
        let hover = |spot: Spot| password.hovered == Some(spot);
        let mut right = x + width - PAD;
        let mut button = |c: &mut Canvas, spot: Spot, label: &str, fill: Tone, ink: Tone, weight: u16| {
            let wide = (c.measure(label, size::text::CARD, weight, 0.0) + 2.0 * pad::CARD_BUTTON).round();
            right -= wide;
            let rect = [right, y, wide, BUTTON_H];
            let fill = if hover(spot) && !matches!(fill, INK | PLATE) { fill.hovered() } else { fill };
            c.plate("button", rect, corner::CARD_BUTTON, fill);
            centred_text(c, "button", label, rect, size::text::CARD, weight, paint(ink));
            if ring == Some(spot) {
                focus_ring(c, rect, corner::CARD_BUTTON);
            }
            hits.push(spot, rect);
            right -= 10.0;
        };
        if password.spots().contains(&Spot::Allow) {
            match password.can_allow() && !checks {
                true => button(c, Spot::Allow, allow, INK, FIELD, 600),
                false => button(c, Spot::Allow, allow, PLATE, QUIET, 500),
            }
        }
        button(c, Spot::Refuse, "Don't allow", KEY, INK, 500);

        let wide = c.measure("Details", size::text::CARD_QUIET, 400, 0.0) + 18.0;
        let rect = [x + PAD, y + 6.0, wide, BUTTON_H - 12.0];
        c.svg("arrow", arrow(password.facts), [rect[0], rect[1] + (rect[3] - 12.0) * 0.5, 12.0, 12.0]);
        line(c, "Details", rect[0] + 18.0, rect[1], rect[3], 13.5, 400, paint(if hover(Spot::Details) { INK } else { QUIET }));
        if ring == Some(Spot::Details) {
            focus_ring(c, rect, 6.0);
        } else {
            c.edge([rect[0] - 8.0, rect[1], rect[2] + 16.0, rect[3]], corner::WORDS, Edge::Plain);
        }
        hits.push(Spot::Details, rect);
    }
}

/// One line of text in the middle of a box `height` tall.
#[allow(clippy::too_many_arguments)]
pub(crate) fn line(c: &mut Canvas, words: &str, x: f32, top: f32, height: f32, size: f32, weight: u16, ink: [f32; 4]) {
    let (h, _) = text::css_box(&c.font, size, weight);
    c.text("line", words, x, top + ((height - h) * 0.5).round(), size, weight, 0.0, ink);
}

#[cfg(test)]
#[path = "tests/password.rs"]
mod tests;
